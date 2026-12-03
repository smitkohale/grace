//! Reading back what an AI actually received (spec §8.2). The scan stores only
//! short summaries; the full text stays in the transcript and is read here, on
//! demand, by line or byte offset:
//! - instruction files Claude Code loaded (`instructions` attachments);
//! - the messages of a request, rebuilt from its `base`, `keep` and `tail`
//!   blob hashes, using the blob index the scan keeps.
//!
//! Nothing read here is stored or shown unredacted: the delivery check only
//! compares it with rule text.

use crate::store::Store;
use anyhow::{Context, Result, bail};
use rusqlite::OptionalExtension;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::PathBuf;

/// One message as the model received it, with its text joined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Message {
    pub role: String,
    pub text: String,
}

/// A request's messages that the transcript keeps a copy of. Claude Code
/// writes a blob only for messages that aren't already chat entries (injected
/// instructions and reminders among them), so `unavailable` counts the rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequestMessages {
    pub messages: Vec<Message>,
    pub unavailable: usize,
}

/// An instruction file Claude Code loaded, and where the transcript says so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstructionLoad {
    pub seq: u64,
    pub line_no: u64,
    /// Which file of that attachment line (one line can load several).
    pub file_index: usize,
    pub path: String,
    /// Claude Code's file type: `Project`, `AutoMem`, …
    pub kind: String,
}

/// A request sent to the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequestRef {
    pub seq: u64,
    pub line_no: u64,
    pub id: String,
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
    match entry["attachment"]["files"][load.file_index]["content"].as_str() {
        Some(content) => Ok(content.to_string()),
        None => bail!(
            "line {} of {} doesn't hold that instruction file any more",
            load.line_no,
            file.display()
        ),
    }
}

pub fn requests(store: &Store, session_ref: i64) -> Result<Vec<RequestRef>> {
    Ok(request_records(store, session_ref)?
        .into_iter()
        .map(|record| RequestRef {
            seq: record.seq,
            line_no: record.line_no,
            id: record.id,
        })
        .collect())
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
        let offset: Option<i64> = store
            .conn()
            .query_row(
                "SELECT offset FROM blobs WHERE session_ref = ?1 AND hash = ?2",
                rusqlite::params![session_ref, hash],
                |row| row.get(0),
            )
            .optional()?;
        let Some(offset) = offset else {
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
        });
    }
    Ok(RequestMessages {
        messages,
        unavailable,
    })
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

fn source_file(store: &Store, session_ref: i64) -> Result<PathBuf> {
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
