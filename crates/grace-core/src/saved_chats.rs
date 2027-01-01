//! Chats that no other program keeps for Grace to read: what apps ask Ollama,
//! and web chats the person saves. Grace writes each one's transcript herself,
//! in `chats` in her own folder, and stores it as a session like any other. So
//! search, evidence and where you left off work the same for them.
//!
//! Redact the words before they come here.

use crate::adapters::{ParseOutcome, ParseState, ParseStats, Parsed, SessionRef};
use crate::store::Store;
use crate::{Event, EventKind, Redactor, ToolId, search};
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// How much of a message the session's list of events shows, as for the AIs
/// that Grace reads.
const SUMMARY_CHARS: usize = 160;
const TITLE_CHARS: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    System,
    Tool,
}

/// One message, redacted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub role: Role,
    pub text: String,
}

/// A chat to keep.
pub struct Chat<'a> {
    pub tool: ToolId,
    /// The same for each save of one chat.
    pub session_id: String,
    /// The first prompt when there's none.
    pub title: Option<String>,
    pub project_path: Option<String>,
    /// A web chat's page.
    pub url: Option<String>,
    pub models: Vec<String>,
    pub messages: &'a [Said],
    /// Tells which chat a request to Ollama goes on with.
    pub fingerprints: &'a [String],
    pub started_at: Option<String>,
    pub last_active_at: String,
}

fn folder(grace_home: &Path) -> PathBuf {
    grace_home.join("chats")
}

/// Where the chat with this name is. `None` when it isn't a name of Grace's:
/// 32 hex digits, and nothing that leads elsewhere.
pub fn place(grace_home: &Path, name: &str) -> Option<PathBuf> {
    let ours = name.len() == 32 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    ours.then(|| folder(grace_home).join(format!("{name}.jsonl")))
}

/// Writes a chat's transcript at `file` and stores it, in place of what was
/// there. Returns the session's number.
pub fn write(store: &mut Store, file: &Path, chat: &Chat) -> Result<i64> {
    let new = !file.exists();
    let text = transcript(chat);
    write_whole(file, &text)?;
    let stored = store_session(store, file, chat, text.len() as u64);
    if stored.is_err() && new {
        // Without its session nothing would ever remove it.
        let _ = std::fs::remove_file(file);
    }
    stored
}

fn write_whole(file: &Path, text: &str) -> Result<()> {
    let parent = file.parent().context("a chat's file is in a folder")?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("couldn't create {}", parent.display()))?;
    let temp = file.with_extension("tmp");
    std::fs::write(&temp, text).with_context(|| format!("couldn't write {}", temp.display()))?;
    std::fs::rename(&temp, file).with_context(|| format!("couldn't save {}", file.display()))
}

/// The lines Grace's own reader of evidence knows (`evidence::line_text`),
/// after one that says what this is.
fn transcript(chat: &Chat) -> String {
    let about = json!({
        "type": "saved-chat",
        "tool": chat.tool,
        "title": chat.title,
        "url": chat.url,
        "savedAt": chat.last_active_at,
    });
    let mut text = format!("{about}\n");
    for said in chat.messages {
        let line = match said.role {
            Role::User => json!({
                "type": "user",
                "message": { "role": "user", "content": said.text },
            }),
            Role::Assistant => json!({
                "type": "assistant",
                "message": { "role": "assistant", "content": said.text },
            }),
            Role::System => json!({ "type": "system", "content": said.text }),
            Role::Tool => json!({
                "type": "user",
                "message": { "role": "user", "content": [
                    { "type": "tool_result", "content": said.text }
                ] },
            }),
        };
        text += &format!("{line}\n");
    }
    text
}

/// A chat's messages, from the transcript Grace wrote.
pub fn read(file: &Path) -> Result<Vec<Said>> {
    let text = std::fs::read_to_string(file)
        .with_context(|| format!("couldn't read {}", file.display()))?;
    let lines = text.lines().skip(1);
    let said = lines.filter_map(|line| {
        let line: Value = serde_json::from_str(line).ok()?;
        let content = &line["message"]["content"];
        let (role, text) = match (line["type"].as_str()?, content.as_str()) {
            ("system", _) => (Role::System, line["content"].as_str()?),
            ("assistant", Some(text)) => (Role::Assistant, text),
            ("user", Some(text)) => (Role::User, text),
            _ => (Role::Tool, content[0]["content"].as_str()?),
        };
        let text = text.to_string();
        Some(Said { role, text })
    });
    Ok(said.collect())
}

fn store_session(store: &mut Store, file: &Path, chat: &Chat, size: u64) -> Result<i64> {
    let source = SessionRef {
        tool: chat.tool,
        session_id: chat.session_id.clone(),
        path: file.to_path_buf(),
        size,
        mtime_ms: None,
    };
    store.write_session(&source, None, true, |writer, _| {
        // Only shortens here: the words came redacted.
        let redactor = Redactor::default();
        let mut turns = 0;
        for (index, said) in chat.messages.iter().enumerate() {
            turns += u32::from(said.role == Role::User);
            let (kind, label) = match said.role {
                Role::User => (EventKind::UserMessage, "user/prompt"),
                Role::Assistant => (EventKind::AssistantMessage, "assistant/text"),
                Role::System => (EventKind::InstructionLoad, "system"),
                Role::Tool => (EventKind::ToolResult, "tool"),
            };
            let event = Event {
                seq: index as u64,
                kind,
                label: label.into(),
                // The first line is about the chat.
                line_no: index as u64 + 2,
                turn: (turns > 0).then_some(turns),
                timestamp: None,
                uuid: None,
                parent_uuid: None,
                model: None,
                summary: redactor.summary(&said.text, SUMMARY_CHARS),
                detail: match said.role {
                    Role::User => json!({ "meta": false }),
                    _ => json!({}),
                },
            };
            let words = search::findable(&event).then(|| Parsed::Words {
                seq: event.seq,
                text: said.text.clone(),
            });
            writer.push(Parsed::Event(event))?;
            if let Some(words) = words {
                writer.push(words)?;
            }
        }
        let prompt =
            |found: Option<&Said>, chars| found.map(|said| redactor.summary(&said.text, chars));
        let mut prompts = chat.messages.iter().filter(|said| said.role == Role::User);
        let first = prompts.next();
        let last = prompts.next_back().or(first);
        let mut state = ParseState::new(&chat.session_id);
        state.turn = turns;
        state.seq = chat.messages.len() as u64;
        state.line_no = state.seq + 1;
        state.info.project_path = chat.project_path.clone();
        state.info.title = chat.title.clone().or_else(|| prompt(first, TITLE_CHARS));
        state.info.first_prompt = prompt(first, SUMMARY_CHARS);
        state.info.last_prompt = prompt(last, SUMMARY_CHARS);
        state.info.models = chat.models.clone();
        state.info.started_at = chat.started_at.clone();
        state.info.last_active_at = Some(chat.last_active_at.clone());
        state.info.turns = turns;
        Ok(ParseOutcome {
            state,
            stats: ParseStats::default(),
        })
    })?;
    let session_ref = at(store, file)?.context("the chat was just stored")?;
    store.conn().execute(
        "INSERT OR REPLACE INTO saved_chats (session_ref, url, messages) VALUES (?1, ?2, ?3)",
        params![
            session_ref,
            chat.url,
            serde_json::to_string(chat.fingerprints)?
        ],
    )?;
    Ok(session_ref)
}

/// The number of the session with this transcript.
pub fn at(store: &Store, file: &Path) -> Result<Option<i64>> {
    let found = store.conn().query_row(
        "SELECT id FROM sessions WHERE source_file = ?1",
        [file.to_string_lossy()],
        |row| row.get(0),
    );
    Ok(found.optional()?)
}

/// Deletes a chat that Grace keeps herself, and its transcript. False when
/// it's gone already, or when it's another program's: those aren't hers.
pub fn delete(store: &mut Store, grace_home: &Path, session_ref: i64) -> Result<bool> {
    let Some(session) = store.session(session_ref)? else {
        return Ok(false);
    };
    let file = PathBuf::from(&session.source_file);
    let name = file.file_stem().and_then(|name| name.to_str());
    if name.and_then(|name| place(grace_home, name)).as_ref() != Some(&file) {
        return Ok(false);
    }
    // The file first: if that fails, the chat is still there to try again.
    match std::fs::remove_file(&file) {
        Err(err) if err.kind() != ErrorKind::NotFound => {
            return Err(err).with_context(|| format!("couldn't delete {}", file.display()));
        }
        _ => {}
    }
    let sql = "DELETE FROM sessions WHERE id = ?1";
    Ok(store.conn().execute(sql, [session_ref])? > 0)
}
