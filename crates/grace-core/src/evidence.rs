//! Reading back what an AI actually received (spec §8.2). The scan stores only
//! short summaries; the full text stays in the transcript and is read here, on
//! demand, by line or byte offset:
//! - instruction files a tool loaded (Claude Code's `instructions`
//!   attachments, Codex's AGENTS.md messages);
//! - the messages of a request, rebuilt from its `base`, `keep` and `tail`
//!   blob hashes, using the blob index the scan keeps (Claude Code only);
//! - tool calls, user messages and tool results in full, from the byte offset
//!   the scan stores with each (parser v3).
//!
//! Codex keeps no requests: what its model had been given is put together from
//! the chat itself (`adapters/codex/context.rs`). Codex puts what a line says
//! in its `payload`, which Claude Code never has.
//!
//! Antigravity has a database, not lines. A step of it is handed on as an
//! object with all it says under `antigravity`, which the others never have;
//! its number stands for both the line and the offset.
//!
//! Nothing read here is stored or shown unredacted: the delivery check and the
//! rule checks only compare it with rule text and patterns.

use crate::ToolId;
use crate::adapters::antigravity::chat::{self, Shared, Step};
use crate::adapters::antigravity::tools;
use crate::adapters::codex::calls::{self, Source};
use crate::adapters::codex::{self, messages};
use crate::store::Store;
use anyhow::{Context, Result, bail};
use rusqlite::OptionalExtension;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

/// One message as the model received it, with its text joined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Message {
    pub role: String,
    pub text: String,
    /// The transcript line holding its copy.
    pub line_no: u64,
}

/// A tool call's name and full input, as the model sent it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolInput {
    pub name: String,
    pub input: Value,
}

/// A tool call the scan stored, and where its line starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CallRef {
    pub seq: u64,
    pub line_no: u64,
    pub turn: Option<u32>,
    pub ts: Option<String>,
    pub tool: String,
    pub tool_use_id: String,
    pub offset: u64,
    /// The folder the AI worked in, for an edit that names its file from there.
    pub folder: Option<String>,
}

/// A request's messages that the transcript keeps a copy of. Claude Code
/// writes a blob only for messages that aren't already chat entries (injected
/// instructions and reminders among them), so `unavailable` counts the rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequestMessages {
    pub messages: Vec<Message>,
    pub unavailable: usize,
}

/// An instruction file a tool loaded, and where the transcript says so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstructionLoad {
    pub seq: u64,
    pub line_no: u64,
    /// Which file of that line (one line can load several).
    pub file_index: usize,
    pub path: String,
    /// Claude Code's file type: `Project`, `AutoMem`, …
    pub kind: String,
    /// It stopped applying here (Codex).
    pub removed: bool,
}

/// A request sent to the model. For Codex, the line of the model's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequestRef {
    pub seq: u64,
    pub line_no: u64,
    /// Empty for Codex.
    pub id: String,
}

/// Whose session it is.
pub(crate) fn tool_of(store: &Store, session_ref: i64) -> Result<Option<ToolId>> {
    let tool: Option<String> = store
        .conn()
        .query_row(
            "SELECT tool FROM sessions WHERE id = ?1",
            [session_ref],
            |row| row.get(0),
        )
        .optional()?;
    Ok(tool.as_deref().and_then(ToolId::parse))
}

/// Whether Codex wrote this session.
pub(crate) fn is_codex(store: &Store, session_ref: i64) -> Result<bool> {
    Ok(tool_of(store, session_ref)? == Some(ToolId::Codex))
}

/// Keeps one of Antigravity's chats open while many questions about it are
/// asked, so it's copied once. Nothing for the other tools.
pub(crate) fn hold(store: &Store, session_ref: i64) -> Result<Option<Shared>> {
    match tool_of(store, session_ref)? {
        Some(ToolId::Antigravity) => chat::shared(&source_file(store, session_ref)?).map(Some),
        _ => Ok(None),
    }
}

/// Whether a session's file is one of Antigravity's: a database, or its log.
fn is_antigravitys(file: &Path) -> bool {
    file.extension() == Some("db".as_ref())
        || file.file_name() == Some("transcript_full.jsonl".as_ref())
}

/// What the places in this file are: "line", or "step" in Antigravity's.
pub fn place_in(file: &str) -> &'static str {
    match is_antigravitys(Path::new(file)) {
        true => ToolId::Antigravity.place(),
        false => "line",
    }
}

pub fn instruction_loads(store: &Store, session_ref: i64) -> Result<Vec<InstructionLoad>> {
    let mut statement = store.conn().prepare(
        "SELECT seq, line_no, detail FROM events WHERE session_ref = ?1 AND kind = 'instruction_load' ORDER BY seq",
    )?;
    let rows = statement.query_map([session_ref], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut loads: Vec<InstructionLoad> = Vec::new();
    for row in rows {
        let (seq, line_no, detail) = row?;
        let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
        let line_no = line_no as u64;
        let file_index = loads.iter().filter(|load| load.line_no == line_no).count();
        loads.push(InstructionLoad {
            seq: seq as u64,
            line_no,
            file_index,
            path: detail["path"].as_str().unwrap_or_default().to_string(),
            kind: detail["type"].as_str().unwrap_or("unknown").to_string(),
            removed: detail["removed"] == true,
        });
    }
    Ok(loads)
}

/// The full text of a loaded instruction file, read back from the transcript.
pub fn instruction_text(store: &Store, session_ref: i64, load: &InstructionLoad) -> Result<String> {
    let file = source_file(store, session_ref)?;
    let line = read_line_number(&file, load.line_no)?;
    let entry: Value = serde_json::from_str(&line).with_context(|| {
        format!(
            "line {} of {} isn't valid JSON",
            load.line_no,
            file.display()
        )
    })?;
    let text = match codex(&entry) {
        Some(payload) => messages::rules_in(payload)
            .get(load.file_index)
            .map(|rules| rules.text),
        None => entry["attachment"]["files"][load.file_index]["content"].as_str(),
    };
    match text {
        Some(text) => Ok(text.to_string()),
        None => bail!(
            "line {} of {} doesn't hold that instruction file any more",
            load.line_no,
            file.display()
        ),
    }
}

/// The requests sent to the model, in order. Codex keeps none, but each answer
/// of its model comes from one, which held everything before it in the chat.
/// Antigravity keeps the last one, so there it's the answers too.
pub fn requests(store: &Store, session_ref: i64) -> Result<Vec<RequestRef>> {
    let tool = tool_of(store, session_ref)?;
    if matches!(tool, Some(ToolId::Codex | ToolId::Antigravity)) {
        return answers(store, session_ref);
    }
    Ok(request_records(store, session_ref)?
        .into_iter()
        .map(|record| RequestRef {
            seq: record.seq,
            line_no: record.line_no,
            id: record.id,
        })
        .collect())
}

/// Every line where Codex's model said or asked for something. A command's
/// record can come later than that, and then says where it was.
fn answers(store: &Store, session_ref: i64) -> Result<Vec<RequestRef>> {
    let mut statement = store.conn().prepare(
        "SELECT seq, line_no, detail FROM events
         WHERE session_ref = ?1 AND kind IN ('assistant_message', 'tool_call') ORDER BY seq",
    )?;
    let mut rows = statement.query([session_ref])?;
    let mut answers = Vec::new();
    while let Some(row) = rows.next()? {
        let detail: Value = serde_json::from_str(&row.get::<_, String>(2)?).unwrap_or(Value::Null);
        let line_no = row.get::<_, i64>(1)? as u64;
        answers.push(RequestRef {
            seq: row.get::<_, i64>(0)? as u64,
            line_no: detail["asked"].as_u64().unwrap_or(line_no),
            id: String::new(),
        });
    }
    answers.sort_by_key(|answer| answer.line_no);
    answers.dedup_by_key(|answer| answer.line_no);
    Ok(answers)
}

/// Every message of a request, in order.
pub fn request_messages(
    store: &Store,
    session_ref: i64,
    request_id: &str,
) -> Result<RequestMessages> {
    let records: HashMap<String, Record> = request_records(store, session_ref)?
        .into_iter()
        .map(|record| (record.id.clone(), record))
        .collect();
    let hashes = message_hashes(&records, request_id)?;
    let file = source_file(store, session_ref)?;
    let mut messages = Vec::with_capacity(hashes.len());
    let mut unavailable = 0;
    for hash in hashes {
        let blob: Option<(i64, i64)> = store
            .conn()
            .query_row(
                "SELECT offset, line_no FROM blobs WHERE session_ref = ?1 AND hash = ?2",
                rusqlite::params![session_ref, hash],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((offset, line_no)) = blob else {
            unavailable += 1;
            continue;
        };
        let line = read_line_at(&file, offset as u64)?;
        let entry: Value = serde_json::from_str(&line)
            .with_context(|| format!("message {hash} in {} isn't valid JSON", file.display()))?;
        messages.push(Message {
            role: entry["message"]["role"]
                .as_str()
                .unwrap_or("unknown")
                .to_string(),
            text: text_of(&entry["message"]["content"]),
            line_no: line_no as u64,
        });
    }
    Ok(RequestMessages {
        messages,
        unavailable,
    })
}

/// The tool calls stored after `after_seq` (all of them for `None`), in order.
pub fn calls_after(
    store: &Store,
    session_ref: i64,
    after_seq: Option<u64>,
) -> Result<Vec<CallRef>> {
    let mut statement = store.conn().prepare(
        "SELECT seq, line_no, turn, ts, detail FROM events
         WHERE session_ref = ?1 AND kind = 'tool_call' AND seq > ?2 ORDER BY seq",
    )?;
    let after = after_seq.map_or(-1, |seq| seq as i64);
    let rows = statement.query_map(rusqlite::params![session_ref, after], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, Option<i64>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, String>(4)?,
        ))
    })?;
    let mut calls = Vec::new();
    for row in rows {
        let (seq, line_no, turn, ts, detail) = row?;
        let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
        // Stored by an older parser: the session is read again on the next scan.
        let Some(offset) = detail["offset"].as_u64() else {
            continue;
        };
        calls.push(CallRef {
            seq: seq as u64,
            line_no: line_no as u64,
            turn: turn.and_then(|t| u32::try_from(t).ok()),
            ts,
            tool: detail["tool"].as_str().unwrap_or_default().to_string(),
            tool_use_id: detail["tool_use_id"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            offset,
            folder: detail["folder"].as_str().map(String::from),
        });
    }
    Ok(calls)
}

/// The transcript entry whose line starts at `offset`.
pub fn entry_at(store: &Store, session_ref: i64, offset: u64) -> Result<Value> {
    let file = source_file(store, session_ref)?;
    if is_antigravitys(&file) {
        let chat = chat::shared(&file)?;
        let step = chat
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .step(offset);
        return step
            .map(|step| json!({ "antigravity": step }))
            .with_context(|| format!("step {offset} of {} can't be read", file.display()));
    }
    let line = read_line_at(&file, offset)?;
    serde_json::from_str(&line).with_context(|| {
        format!(
            "the line at byte {offset} of {} isn't valid JSON",
            file.display()
        )
    })
}

/// What a line of a Codex session says.
fn codex(entry: &Value) -> Option<&Value> {
    entry.get("payload").filter(|payload| payload.is_object())
}

/// The step of an Antigravity chat that an entry is.
fn antigravity(entry: &Value) -> Option<Step> {
    serde_json::from_value(entry.get("antigravity")?.clone()).ok()
}

/// What `call` was given, in full, if the entry holds it.
pub fn tool_input(entry: &Value, call: &CallRef) -> Option<ToolInput> {
    if let Some(step) = antigravity(entry) {
        let mut calls = step.calls.iter();
        let asked = calls.find(|asked| asked.id == call.tool_use_id)?;
        return Some(ToolInput {
            // Which shell it is depends on the chat's folder.
            name: call.tool.clone(),
            input: tools::known(&asked.tool, &asked.args, None).input,
        });
    }
    if let Some(payload) = codex(entry) {
        let record = calls::record_in(payload)?;
        let (_, found) = record.numbered().find(|(id, _)| *id == call.tool_use_id)?;
        return Some(ToolInput {
            // A line can leave out which shell ran a command.
            name: call.tool.clone(),
            input: found.input(call.folder.as_deref().unwrap_or_default()),
        });
    }
    let block = entry["message"]["content"]
        .as_array()?
        .iter()
        .find(|block| block["type"] == "tool_use" && block["id"] == call.tool_use_id.as_str())?;
    Some(ToolInput {
        name: block["name"].as_str()?.to_string(),
        input: block["input"].clone(),
    })
}

/// A user entry's own words: its text, without tool results.
pub fn user_text(entry: &Value) -> String {
    if let Some(step) = antigravity(entry) {
        return match step.is(chat::USER_INPUT) {
            true => chat::persons_words(&step.text),
            false => step.text,
        };
    }
    if let Some(payload) = codex(entry) {
        return messages::prompt_in(payload).map_or_else(String::new, |prompt| prompt.words);
    }
    match &entry["message"]["content"] {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The text of the result for `tool_use_id`, if the entry holds it.
pub fn tool_result_text(entry: &Value, tool_use_id: &str) -> Option<String> {
    if let Some(step) = antigravity(entry) {
        let of = step.result_of.as_ref().map(|call| call.id.as_str());
        return (of == Some(tool_use_id)).then_some(step.text);
    }
    if let Some(payload) = codex(entry) {
        // A line holds one answer, though not always under the call's own id:
        // a program's can come with the call that waited for it.
        let answer = match calls::record_in(payload).map(|record| record.from) {
            Some(Source::Ran(answer)) => answer,
            _ => calls::answer_in(payload).map(|(_, answer)| answer),
        };
        return answer.map(|answer| answer.text);
    }
    entry["message"]["content"]
        .as_array()?
        .iter()
        .find(|block| block["type"] == "tool_result" && block["tool_use_id"] == tool_use_id)
        .map(|block| text_of(&block["content"]))
}

struct Record {
    seq: u64,
    line_no: u64,
    id: String,
    base: Option<String>,
    keep: usize,
    tail: Vec<String>,
}

fn request_records(store: &Store, session_ref: i64) -> Result<Vec<Record>> {
    let mut statement = store.conn().prepare(
        "SELECT seq, line_no, detail FROM events WHERE session_ref = ?1 AND label = 'api-request' ORDER BY seq",
    )?;
    let rows = statement.query_map([session_ref], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut records = Vec::new();
    for row in rows {
        let (seq, line_no, detail) = row?;
        let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
        let Some(id) = detail["request_id"].as_str() else {
            continue;
        };
        records.push(Record {
            seq: seq as u64,
            line_no: line_no as u64,
            id: id.to_string(),
            base: detail["base"].as_str().map(String::from),
            keep: detail["keep"].as_u64().unwrap_or(0) as usize,
            tail: detail["tail_hashes"]
                .as_array()
                .map(|tail| {
                    tail.iter()
                        .filter_map(|h| h.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default(),
        });
    }
    Ok(records)
}

/// A request's message list: the first `keep` messages of its base request,
/// then its own tail. Bases chain back to a request that starts fresh.
fn message_hashes(records: &HashMap<String, Record>, request_id: &str) -> Result<Vec<String>> {
    let mut chain = Vec::new();
    let mut current = Some(request_id.to_string());
    while let Some(id) = current {
        if chain.len() > 100_000 {
            bail!("request {request_id} refers back to itself");
        }
        let Some(record) = records.get(&id) else {
            bail!("the transcript has no request {id}");
        };
        current = record.base.clone();
        chain.push(record);
    }
    let mut hashes: Vec<String> = Vec::new();
    for record in chain.into_iter().rev() {
        if record.base.is_some() {
            hashes.truncate(record.keep);
        } else {
            hashes.clear();
        }
        hashes.extend(record.tail.iter().cloned());
    }
    Ok(hashes)
}

/// A message's text: plain string content, or its text blocks and tool results joined.
fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| match block["type"].as_str() {
                Some("text") => block["text"].as_str().map(String::from),
                Some("tool_result") => Some(text_of(&block["content"])),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

pub(crate) fn source_file(store: &Store, session_ref: i64) -> Result<PathBuf> {
    let path: Option<String> = store
        .conn()
        .query_row(
            "SELECT source_file FROM sessions WHERE id = ?1",
            [session_ref],
            |row| row.get(0),
        )
        .optional()?;
    match path {
        Some(path) => Ok(PathBuf::from(path)),
        None => bail!("there's no session {session_ref}"),
    }
}

fn read_line_at(path: &std::path::Path, offset: u64) -> Result<String> {
    let mut reader = BufReader::new(
        File::open(path).with_context(|| format!("couldn't open {}", path.display()))?,
    );
    reader.seek(SeekFrom::Start(offset))?;
    let mut buf = Vec::new();
    reader.read_until(b'\n', &mut buf)?;
    Ok(String::from_utf8_lossy(&buf).trim().to_string())
}

/// The transcript's lines with these numbers, read in one pass. Lines past
/// the end are left out.
pub fn lines_at(path: &std::path::Path, wanted: &BTreeSet<u64>) -> Result<HashMap<u64, String>> {
    let mut found = HashMap::new();
    each_line(path, wanted, |line_no, text| {
        found.insert(line_no, text.to_string());
    })?;
    Ok(found)
}

/// Hands over the transcript's lines with these numbers, one after the other.
pub(crate) fn each_line(
    path: &std::path::Path,
    wanted: &BTreeSet<u64>,
    mut each: impl FnMut(u64, &str),
) -> Result<()> {
    let Some(&last) = wanted.last() else {
        return Ok(());
    };
    if is_antigravitys(path) {
        let chat = chat::shared(path)?;
        let mut chat = chat.lock().unwrap_or_else(PoisonError::into_inner);
        // The steps of the request on record come with what it sent.
        let request = chat.request();
        for &step in wanted {
            let sent = request.as_ref().filter(|sent| sent.steps.contains(&step));
            if let Some(read) = chat.step(step) {
                let entry = json!({ "antigravity": read, "sent": sent.map(|sent| sent.text()) });
                each(step, &entry.to_string());
            }
        }
        return Ok(());
    }
    let mut reader = BufReader::with_capacity(
        256 * 1024,
        File::open(path).with_context(|| format!("couldn't open {}", path.display()))?,
    );
    let mut buf = Vec::new();
    for line_no in 1..=last {
        buf.clear();
        if reader.read_until(b'\n', &mut buf)? == 0 {
            break;
        }
        if wanted.contains(&line_no) {
            each(line_no, String::from_utf8_lossy(&buf).trim());
        }
    }
    Ok(())
}

/// What a transcript line says, as plain text for the evidence view: a
/// message's words and tool calls, a tool's result, or the files an
/// instruction load held. Other entries are named by their type.
pub fn line_text(entry: &Value) -> String {
    if let Some(step) = antigravity(entry) {
        return step_text(&step);
    }
    let kind = entry["type"].as_str().unwrap_or_default();
    if let Some(payload) = codex(entry) {
        return codex_text(kind, payload);
    }
    match kind {
        "user" | "assistant" | "api-request-blob" => message_text(&entry["message"]["content"]),
        "attachment" => attachment_text(&entry["attachment"]),
        "system" => match entry["content"].as_str() {
            Some(text) => text.to_string(),
            None => format!(
                "A system entry ({})",
                entry["subtype"].as_str().unwrap_or("other")
            ),
        },
        "api-request" => "A request sent to the model.".to_string(),
        "" => String::new(),
        other => format!("An entry of type {other}."),
    }
}

fn step_text(step: &Step) -> String {
    let words = match step.is(chat::USER_INPUT) {
        true => chat::persons_words(&step.text),
        false => step.text.clone(),
    };
    let calls = step.calls.iter().map(|asked| {
        let known = tools::known(&asked.tool, &asked.args, None);
        let name = match asked.tool.as_str() {
            tools::RUN_COMMAND => "Command",
            other => other,
        };
        format!("{name}: {}", call_text(&known.input))
    });
    let words = Some(words).filter(|words| !words.trim().is_empty());
    let said: Vec<String> = words.into_iter().chain(calls).collect();
    match (said.is_empty(), step.kind.as_deref()) {
        (false, _) => said.join("\n"),
        (true, Some(chat::USER_INPUT)) => "(no text)".to_string(),
        (true, kind) => format!(
            "A step of type {}, with no words on record.",
            kind.unwrap_or("unknown")
        ),
    }
}

fn codex_text(kind: &str, payload: &Value) -> String {
    if let Some(prompt) = messages::prompt_in(payload) {
        return match prompt.words.is_empty() {
            true => "(an image)".to_string(),
            false => prompt.words,
        };
    }
    if let (true, Some(model)) = (kind == "turn_context", payload["model"].as_str()) {
        return format!("The model from here on: {model}.");
    }
    let mut said = match payload["replacement_history"].as_array() {
        // Everything a compaction kept.
        Some(kept) => kept.iter().flat_map(codex_message).collect(),
        None => codex_message(payload),
    };
    if let Some(record) = calls::record_in(payload) {
        said.extend(record.calls.iter().map(|call| {
            let tool = call.tool("Command");
            format!("{tool}: {}", call_text(&call.input("")))
        }));
        if let Source::Ran(Some(answer)) = record.from {
            said.push(answer.text);
        }
    } else if let Some((_, answer)) = calls::answer_in(payload) {
        said.push(answer.text);
    }
    match said.is_empty() {
        true => format!("An entry of type {}.", codex::label(kind, payload)),
        false => said.join("\n"),
    }
}

/// What a message says: the rules, if they're in it, or else all of it.
fn codex_message(message: &Value) -> Vec<String> {
    let rules = messages::rules_in(message);
    if rules.is_empty() {
        let parts = messages::parts(message);
        return parts.map(|(_, text)| text.to_string()).collect();
    }
    let rules = rules.iter().map(|rules| match rules.removed {
        true => "AGENTS.md no longer applies.".to_string(),
        false => format!("AGENTS.md:\n{}", rules.text),
    });
    rules.collect()
}

fn message_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| match block["type"].as_str() {
                Some("text") => block["text"].as_str().map(String::from),
                Some("tool_use") => Some(format!(
                    "{}: {}",
                    block["name"].as_str().unwrap_or("A tool"),
                    call_text(&block["input"])
                )),
                Some("tool_result") => Some(text_of(&block["content"])),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// A tool call's input: the command, or the file and what was written to it.
fn call_text(input: &Value) -> String {
    if let Some(command) = input["command"].as_str() {
        return command.to_string();
    }
    let file = input["file_path"]
        .as_str()
        .or_else(|| input["notebook_path"].as_str());
    let written = ["new_string", "content", "new_source"]
        .iter()
        .find_map(|key| input[*key].as_str());
    if let (Some(file), Some(to)) = (file, input["moved_to"].as_str()) {
        return format!("{file} (moved to {to})");
    }
    if let (Some(file), true) = (file, input["deleted"] == true) {
        return format!("{file} (deleted)");
    }
    match (file, written) {
        (Some(file), Some(text)) => format!("{file}\n{text}"),
        (Some(file), None) => file.to_string(),
        _ => input.to_string(),
    }
}

fn attachment_text(attachment: &Value) -> String {
    match attachment["type"].as_str() {
        Some("instructions") => attachment["files"]
            .as_array()
            .map(|files| {
                files
                    .iter()
                    .map(|file| {
                        format!(
                            "{}:\n{}",
                            file["path"].as_str().unwrap_or("A file"),
                            file["content"].as_str().unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n")
            })
            .unwrap_or_default(),
        Some(other) => format!("An attachment of type {other}."),
        None => String::new(),
    }
}

/// The transcript entry on a line whose offset isn't stored.
pub(crate) fn entry_on(store: &Store, session_ref: i64, line_no: u64) -> Result<Value> {
    let file = source_file(store, session_ref)?;
    Ok(serde_json::from_str(&read_line_number(&file, line_no)?)?)
}

fn read_line_number(path: &std::path::Path, line_no: u64) -> Result<String> {
    let mut reader = BufReader::with_capacity(
        256 * 1024,
        File::open(path).with_context(|| format!("couldn't open {}", path.display()))?,
    );
    let mut buf = Vec::new();
    for _ in 0..line_no {
        buf.clear();
        if reader.read_until(b'\n', &mut buf)? == 0 {
            bail!("{} is shorter than {line_no} lines now", path.display());
        }
    }
    Ok(String::from_utf8_lossy(&buf).trim().to_string())
}
