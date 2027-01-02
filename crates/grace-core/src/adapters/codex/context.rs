//! What Codex had given its model at a point in a chat (spec §8.2).
//!
//! Codex keeps no copy of its requests, but its session file holds everything
//! that went into them: the rules, the person's prompts, what Codex and hooks
//! added, and what the tools answered. Each answer of the model builds on all
//! of it so far. A compaction starts over with what it kept, and a fork goes
//! on from part of another chat's file.
//!
//! The model's own words aren't collected: a rule it repeats hasn't arrived.

use super::super::parser::str_at;
use super::{calls, kinds, messages};
use crate::store::Store;
use anyhow::{Context, Result, bail};
use rusqlite::Row;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The person's prompt.
    Prompt,
    /// What Codex or a hook added.
    Added,
    /// What a tool answered.
    Output,
}

/// Something the model was given, apart from AGENTS.md.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Part {
    /// Which of [`Given::chats`] it's from.
    pub chat: usize,
    pub line_no: u64,
    pub kind: Kind,
    pub text: String,
}

/// The AGENTS.md that applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InForce {
    pub chat: usize,
    pub line_no: u64,
    pub text: String,
    /// How many of [`Given::parts`] came before it.
    pub after: usize,
}

/// Why some of what the model was given isn't on record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Missing {
    /// The chat it goes on from isn't there any more.
    Parent,
    /// Older versions don't say what a compaction kept.
    Kept,
}

impl Missing {
    pub fn why(self) -> &'static str {
        match self {
            Missing::Parent => "The chat it continues isn't on this computer.",
            Missing::Kept => "Codex didn't write down what it kept when it summarised this chat.",
        }
    }
}

/// A chat's file, as Grace knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Chat {
    pub session_ref: i64,
    pub session_id: String,
    pub file: PathBuf,
}

/// Everything the model had been given.
#[derive(Debug, Clone, Default)]
pub(crate) struct Given {
    /// The chat itself, then the one it goes on from, and so on.
    pub chats: Vec<Chat>,
    /// In the order they came.
    pub parts: Vec<Part>,
    pub rules: Option<InForce>,
    pub missing: Option<Missing>,
    /// It has a summary of the chat before, which only Codex can read.
    pub sealed: bool,
}

impl Given {
    pub fn text(&self) -> String {
        let rules = self.rules.iter().map(|rules| rules.text.as_str());
        let parts = self.parts.iter().map(|part| part.text.as_str());
        rules.chain(parts).collect::<Vec<_>>().join("\n")
    }
}

/// Goes through a chat once, and hands `look` what the model had been given
/// before each of these lines.
pub(crate) fn given_before(
    store: &Store,
    session_ref: i64,
    lines: &BTreeSet<u64>,
    look: &mut dyn FnMut(u64, &Given),
) -> Result<()> {
    let Some(&last) = lines.last() else {
        return Ok(());
    };
    let Some(chat) = chats(store, "id = ?1", session_ref)?.pop() else {
        bail!("there's no session {session_ref}");
    };
    let mut reading = Reading {
        store,
        given: Given::default(),
    };
    let next = reading.follow(chat, None, &mut |line_no, given| {
        if lines.contains(&line_no) {
            look(line_no, given);
        }
        line_no < last
    })?;
    for &line_no in lines.range(next..) {
        look(line_no, &reading.given);
    }
    Ok(())
}

/// Whether the model had an AGENTS.md before this line, from this chat or one
/// that it continues.
pub(crate) fn had_rules_before(store: &Store, session_ref: i64, line_no: u64) -> Result<bool> {
    let mut had = false;
    let look = &mut |_, given: &Given| had = given.rules.is_some();
    given_before(store, session_ref, &BTreeSet::from([line_no]), look)?;
    Ok(had)
}

fn chats(store: &Store, which: &str, key: impl rusqlite::ToSql) -> Result<Vec<Chat>> {
    let query = format!("SELECT id, session_id, source_file FROM sessions WHERE {which}");
    let mut statement = store.conn().prepare(&query)?;
    let chat = |row: &Row| {
        Ok(Chat {
            session_ref: row.get(0)?,
            session_id: row.get(1)?,
            file: PathBuf::from(row.get::<_, String>(2)?),
        })
    };
    let found = statement.query_map([key], chat)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

struct Reading<'s> {
    store: &'s Store,
    given: Given,
}

impl Reading<'_> {
    /// Reads a chat's file, up to byte `end` if there is one. `before` sees
    /// each line's number first, and says whether to go on. Gives the number
    /// after the last line it saw.
    fn follow(
        &mut self,
        chat: Chat,
        end: Option<u64>,
        before: &mut dyn FnMut(u64, &Given) -> bool,
    ) -> Result<u64> {
        let file = File::open(&chat.file)
            .with_context(|| format!("couldn't open {}", chat.file.display()))?;
        let index = self.given.chats.len();
        self.given.chats.push(chat);
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        let mut line = Vec::new();
        let (mut line_no, mut offset) = (1, 0);
        while end.is_none_or(|end| offset < end) {
            line.clear();
            offset += reader.read_until(b'\n', &mut line)? as u64;
            // The end, or a line that's still being written.
            if line.last() != Some(&b'\n') {
                break;
            }
            if !before(line_no, &self.given) {
                return Ok(line_no + 1);
            }
            self.take(index, line_no, &String::from_utf8_lossy(&line))?;
            line_no += 1;
        }
        Ok(line_no)
    }

    fn take(&mut self, chat: usize, line_no: u64, line: &str) -> Result<()> {
        let matters = match kinds(line) {
            // Older forks repeat the first chat's own header.
            Some(("session_meta", _)) => line_no == 1,
            Some(("compacted", _)) => true,
            Some(("response_item", Some(inner))) => {
                inner == "message" || inner.ends_with("_call_output")
            }
            Some(("response_item", None)) | None => true,
            Some(_) => false,
        };
        if !matters {
            return Ok(());
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            return Ok(());
        };
        let payload = &entry["payload"];
        match str_at(&entry, "type") {
            Some("session_meta") if line_no == 1 => self.goes_on_from(&payload["history_base"])?,
            Some("compacted") => self.starts_over(chat, line_no, payload),
            Some("response_item") => self.item(chat, line_no, payload, &[]),
            _ => {}
        }
        Ok(())
    }

    /// A fork's file holds only what's new. The rest is in the first chat's,
    /// up to a point.
    fn goes_on_from(&mut self, base: &Value) -> Result<()> {
        let Some(id) = str_at(base, "thread_id") else {
            return Ok(());
        };
        let end = base["end_byte_offset"].as_u64().unwrap_or(u64::MAX);
        let known = self.given.chats.iter().any(|chat| chat.session_id == id);
        let whole = |chat: &Chat| chat.file.metadata().is_ok_and(|file| file.len() >= end);
        let mut found = chats(self.store, "session_id = ?1 AND tool = 'codex'", id)?;
        found.retain(whole);
        match found.pop() {
            Some(chat) if !known => {
                self.follow(chat, Some(end), &mut |_, _| true)?;
            }
            _ => self.given.missing = Some(Missing::Parent),
        }
        Ok(())
    }

    fn starts_over(&mut self, chat: usize, line_no: u64, payload: &Value) {
        let before = std::mem::take(&mut self.given.parts);
        self.given.rules = None;
        self.given.sealed = false;
        self.given.missing = None;
        match payload["replacement_history"].as_array() {
            Some(kept) => {
                for item in kept {
                    self.item(chat, line_no, item, &before);
                }
            }
            None => self.given.missing = Some(Missing::Kept),
        }
    }

    /// Something for the model. What a compaction kept from `before` keeps
    /// the line where it was first said.
    fn item(&mut self, chat: usize, line_no: u64, item: &Value, before: &[Part]) {
        let part = |kind: Kind, text: &str| {
            let mut kept = before.iter();
            let first = kept.rfind(|part| part.kind == kind && part.text == text);
            first.cloned().unwrap_or_else(|| Part {
                chat,
                line_no,
                kind,
                text: text.to_string(),
            })
        };
        match str_at(item, "type").unwrap_or_default() {
            "message" => {
                let role = str_at(item, "role");
                if !matches!(role, Some("user" | "developer")) {
                    return;
                }
                for (kind, text) in messages::parts(item) {
                    if let Some(rules) = messages::rules(kind, text) {
                        self.given.rules = (!rules.removed).then(|| InForce {
                            chat,
                            line_no,
                            text: rules.text.to_string(),
                            after: self.given.parts.len(),
                        });
                    } else {
                        let typed = role == Some("user") && messages::is_typed(kind, text);
                        let kind = if typed { Kind::Prompt } else { Kind::Added };
                        self.given.parts.push(part(kind, text));
                    }
                }
            }
            "function_call_output" | "custom_tool_call_output" => {
                let text = calls::output_text(&item["output"]);
                self.given.parts.push(part(Kind::Output, &text));
            }
            "compaction" | "compaction_summary" | "context_compaction" => {
                self.given.sealed = item["encrypted_content"].is_string();
            }
            _ => {}
        }
    }
}
