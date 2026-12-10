//! Grace's hook log (design §6): one JSON line for each decision of Grace's
//! hook, in `~/.grace/logs/hooks-YYYY-MM-DD.jsonl` (UTC dates), kept for 30
//! days. Scans read it to tell a call the hook refused from a break, and to
//! see whether a block was on when a rule broke. Only the hook writes it.

use crate::timefmt;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How many days of logs and per-session notes Grace keeps.
pub const KEEP_DAYS: i64 = 30;
const DAY_MS: i64 = 86_400_000;

/// One decision of the hook. `matched` is redacted, and transcript text never
/// lands here: only the rule, the part that matched and plain facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub ts: String,
    pub project: Option<String>,
    pub session_id: String,
    pub tool_use_id: Option<String>,
    pub input_hash: String,
    pub tool: String,
    pub decision: Decision,
    pub rule_id: Option<String>,
    pub matched: Option<String>,
    /// Grace's own time for the call, in milliseconds.
    pub ms: f64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Deny,
    Allow,
    /// Something of Grace's own went wrong, so the call went ahead.
    Error,
    /// Context sent to the model (SessionStart).
    Context,
}

/// Entries read back, oldest first, and how many lines couldn't be read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HookLog {
    pub entries: Vec<Entry>,
    pub unreadable: usize,
}

pub fn logs_dir(grace_home: &Path) -> PathBuf {
    grace_home.join("logs")
}

/// Where the hook keeps its per-session notes.
pub fn state_dir(grace_home: &Path) -> PathBuf {
    grace_home.join("state")
}

/// Adds one entry to its day's file in a single write, so hook runs that
/// Claude Code starts in parallel can't interleave within a line (the M2
/// spike saw that happen). The first entry of a day also removes logs and
/// notes older than 30 days.
pub fn append(grace_home: &Path, entry: &Entry) -> Result<()> {
    let ms = timefmt::parse_rfc3339_ms(&entry.ts).unwrap_or_else(timefmt::now_ms);
    let dir = logs_dir(grace_home);
    fs::create_dir_all(&dir).with_context(|| format!("couldn't create {}", dir.display()))?;
    let path = dir.join(format!("hooks-{}.jsonl", day(ms)));
    let new_day = !path.exists();
    let mut line = serde_json::to_string(entry)?;
    line.push('\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(line.as_bytes()))
        .with_context(|| format!("couldn't write {}", path.display()))?;
    if new_day {
        prune(grace_home, ms);
    }
    Ok(())
}

/// Every entry from `since_ms` on. A line that can't be read is counted and
/// skipped.
pub fn read_since(grace_home: &Path, since_ms: i64) -> Result<HookLog> {
    let dir = logs_dir(grace_home);
    let since_day = day(since_ms.max(0));
    let mut files: Vec<(String, PathBuf)> = match fs::read_dir(&dir) {
        Ok(found) => found
            .flatten()
            .filter_map(|file| {
                let name = file.file_name().to_string_lossy().into_owned();
                let date = log_day(&name)?.to_string();
                (date >= since_day).then(|| (date, file.path()))
            })
            .collect(),
        Err(err) if err.kind() == ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(err).with_context(|| format!("couldn't read {}", dir.display())),
    };
    files.sort();
    let mut log = HookLog::default();
    for (_, path) in files {
        let bytes = fs::read(&path).with_context(|| format!("couldn't read {}", path.display()))?;
        for line in String::from_utf8_lossy(&bytes).lines() {
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Entry>(line) {
                Ok(entry) => {
                    if timefmt::parse_rfc3339_ms(&entry.ts).is_some_and(|ms| ms >= since_ms) {
                        log.entries.push(entry);
                    }
                }
                Err(_) => log.unreadable += 1,
            }
        }
    }
    Ok(log)
}

impl HookLog {
    /// The hook's entry for one tool call in a session: by its tool-use ID,
    /// or else by the hash of its input. The latest one wins.
    pub fn find(
        &self,
        session_id: &str,
        tool_use_id: Option<&str>,
        input_hash: &str,
    ) -> Option<&Entry> {
        let in_session = || {
            self.entries
                .iter()
                .rev()
                .filter(move |entry| entry.session_id == session_id)
        };
        tool_use_id
            .and_then(|id| in_session().find(|entry| entry.tool_use_id.as_deref() == Some(id)))
            .or_else(|| in_session().find(|entry| entry.input_hash == input_hash))
    }

    /// How many calls the hook refused for this project's rule since `since_ms`.
    pub fn blocked(&self, project: &str, rule_id: &str, since_ms: i64) -> usize {
        let project = folder_key(project);
        self.entries
            .iter()
            .filter(|entry| {
                entry.decision == Decision::Deny
                    && entry.rule_id.as_deref() == Some(rule_id)
                    && entry
                        .project
                        .as_deref()
                        .is_some_and(|p| folder_key(p) == project)
                    && timefmt::parse_rfc3339_ms(&entry.ts).is_some_and(|ms| ms >= since_ms)
            })
            .count()
    }
}

/// A hash of one tool call's input: FNV-1a (64-bit) over the tool's name and
/// the input as JSON with every object's keys sorted, so key order doesn't
/// matter. Scans match calls by it when the log has no tool-use ID for them.
pub fn input_hash(tool: &str, input: &Value) -> String {
    let mut hash = Fnv::default();
    hash.feed(tool.as_bytes());
    hash.feed(b"\n");
    canonical(input, &mut hash);
    format!("{:016x}", hash.0)
}

struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

impl Write for Fnv {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.feed(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Feeds `value` as compact JSON with sorted keys, without building the text:
/// a Write can hold megabytes.
fn canonical(value: &Value, out: &mut Fnv) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.feed(b"{");
            for (n, key) in keys.into_iter().enumerate() {
                if n > 0 {
                    out.feed(b",");
                }
                let _ = serde_json::to_writer(&mut *out, key);
                out.feed(b":");
                canonical(&map[key], out);
            }
            out.feed(b"}");
        }
        Value::Array(items) => {
            out.feed(b"[");
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.feed(b",");
                }
                canonical(item, out);
            }
            out.feed(b"]");
        }
        scalar => {
            let _ = serde_json::to_writer(&mut *out, scalar);
        }
    }
}

fn day(ms: i64) -> String {
    timefmt::format_rfc3339_ms(ms)[..10].to_string()
}

/// The date in a log file's name, `hooks-YYYY-MM-DD.jsonl`.
fn log_day(name: &str) -> Option<&str> {
    let date = name.strip_prefix("hooks-")?.strip_suffix(".jsonl")?;
    let bytes = date.as_bytes();
    (bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && date.chars().all(|c| c.is_ascii_digit() || c == '-'))
    .then_some(date)
}

/// One folder's spelling for comparing: `/` between folders, no trailing `/`,
/// and no case on Windows.
fn folder_key(path: &str) -> String {
    let path = path.replace('\\', "/");
    let path = path
        .strip_prefix("//?/")
        .unwrap_or(&path)
        .trim_end_matches('/');
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_string()
    }
}

/// Removes logs and per-session notes older than 30 days. Best effort: a file
/// that can't go now goes on a later day.
fn prune(grace_home: &Path, now_ms: i64) {
    let cutoff_ms = now_ms - KEEP_DAYS * DAY_MS;
    let cutoff_day = day(cutoff_ms.max(0));
    if let Ok(found) = fs::read_dir(logs_dir(grace_home)) {
        for file in found.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if log_day(&name).is_some_and(|date| date < cutoff_day.as_str()) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
    let cutoff = SystemTime::UNIX_EPOCH + Duration::from_millis(cutoff_ms.max(0) as u64);
    if let Ok(found) = fs::read_dir(state_dir(grace_home)) {
        for file in found.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let old = file
                .metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|modified| modified < cutoff);
            if name.starts_with("claude-code-") && old {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}
