//! The log beside a chat: one JSON object per line, not always in order. It's
//! the whole chat when the database can't be read, and the words of results
//! and notices when it can, since nobody knows where the database has those.

use super::super::parser::{refuse_credentials, str_at};
use super::db::MAX_BLOB;
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// The most one line may hold.
const MAX_LINE: u64 = MAX_BLOB as u64;
const INDEX: &str = r#"{"step_index":"#;

pub(super) struct Log {
    file: BufReader<File>,
    /// Where each step's line starts.
    lines: BTreeMap<u64, u64>,
    /// Lines that can't be read.
    pub bad: u64,
}

impl Log {
    pub fn open(path: &Path) -> Result<Log> {
        refuse_credentials(path)?;
        let file = File::open(path).with_context(|| format!("couldn't open {}", path.display()))?;
        let mut log = Log {
            file: BufReader::with_capacity(256 * 1024, file),
            lines: BTreeMap::new(),
            bad: 0,
        };
        let (mut at, mut line) = (0, Vec::new());
        loop {
            line.clear();
            let read = (&mut log.file)
                .take(MAX_LINE)
                .read_until(b'\n', &mut line)? as u64;
            let whole = line.last() == Some(&b'\n');
            if !whole && read < MAX_LINE {
                // The end, or a line that's still being written.
                return Ok(log);
            }
            let rest = match whole {
                true => 0,
                false => log.file.skip_until(b'\n')? as u64,
            };
            match step_index(&line).filter(|_| whole) {
                // Of one written twice, the later one knows more.
                Some(step) => {
                    log.lines.insert(step, at);
                }
                None if line.trim_ascii().is_empty() => {}
                None => log.bad += 1,
            }
            at += read + rest;
        }
    }

    pub fn steps(&self) -> impl Iterator<Item = u64> {
        self.lines.keys().copied()
    }

    pub fn first(&self) -> Option<u64> {
        self.lines.keys().next().copied()
    }

    /// A step's line.
    pub fn line(&mut self, step: u64) -> Option<Value> {
        self.file
            .seek(SeekFrom::Start(*self.lines.get(&step)?))
            .ok()?;
        let mut line = Vec::new();
        (&mut self.file)
            .take(MAX_LINE)
            .read_until(b'\n', &mut line)
            .ok()?;
        serde_json::from_slice(&line).ok()
    }
}

/// Which step a line is about, without reading the rest when that comes
/// first: a line can be megabytes.
fn step_index(line: &[u8]) -> Option<u64> {
    if let Some(rest) = line.strip_prefix(INDEX.as_bytes()) {
        let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
        let ends = matches!(rest.get(digits), Some(b',' | b'}'));
        let closed = line.trim_ascii_end().last() == Some(&b'}');
        if digits > 0 && ends && closed {
            return std::str::from_utf8(&rest[..digits]).ok()?.parse().ok();
        }
    }
    serde_json::from_slice::<Value>(line).ok()?["step_index"].as_u64()
}

/// What a result says, without the times that Antigravity puts before it, and
/// whether those say that it finished.
pub(super) fn output(line: &Value) -> (String, bool) {
    let mut text = str_at(line, "content").unwrap_or_default();
    let mut finished = false;
    for (head, ends) in [("Created At:", false), ("Completed At:", true)] {
        if text.starts_with(head) {
            text = text.split_once('\n').map_or("", |(_, rest)| rest);
            finished |= ends;
        }
    }
    let text = match (text.trim().is_empty(), str_at(line, "error")) {
        (true, Some(error)) => error,
        _ => text,
    };
    (text.to_string(), finished)
}
