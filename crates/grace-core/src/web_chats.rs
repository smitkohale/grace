//! Chats the person saves from ChatGPT, Claude or Gemini with the browser
//! extension (spec §8.7). Each save is a snapshot of what the page held.
//!
//! What's in one is data. An AI or a web page may have written it, so wherever
//! Grace passes some of it on, she quotes it.

use crate::saved_chats::{self, Chat, Role, Said};
use crate::store::Store;
use crate::{Redactor, ToolId, timefmt};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::Path;

const TITLE_CHARS: usize = 120;
const MOST_ID_CHARS: usize = 200;
const MOST_URL_CHARS: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Site {
    ChatGpt,
    Claude,
    Gemini,
}

impl Site {
    pub fn tool(self) -> ToolId {
        match self {
            Site::ChatGpt => ToolId::ChatGpt,
            Site::Claude => ToolId::Claude,
            Site::Gemini => ToolId::Gemini,
        }
    }

    fn address(self) -> &'static str {
        match self {
            Site::ChatGpt => "https://chatgpt.com/",
            Site::Claude => "https://claude.ai/",
            Site::Gemini => "https://gemini.google.com/",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum From {
    User,
    Assistant,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Message {
    pub role: From,
    pub text: String,
}

/// A chat as the extension sends it.
#[derive(Debug, Clone, Deserialize)]
pub struct Sent {
    pub site: Site,
    /// A temporary chat has none.
    pub chat_id: Option<String>,
    pub url: String,
    pub title: String,
    pub project_id: Option<i64>,
    pub messages: Vec<Message>,
}

impl Sent {
    /// Whether it's what the extension promises to send.
    pub fn fits(&self) -> bool {
        let id = self.chat_id.as_deref().is_none_or(|id| {
            !id.is_empty() && id.chars().count() <= MOST_ID_CHARS && !id.contains(char::is_control)
        });
        // Connections and the chat's page can show it as a link.
        let url = self.url.starts_with(self.site.address())
            && self.url.len() <= MOST_URL_CHARS
            && !self.url.contains(['?', '#'])
            && !self.url.contains(char::is_control);
        let messages = !self.messages.is_empty()
            && self.messages.iter().all(|message| !message.text.is_empty());
        id && url && messages
    }
}

/// Keeps a chat under `name`, which is random and names this save.
pub fn save(
    store: &mut Store,
    grace_home: &Path,
    name: &str,
    sent: &Sent,
    project_path: Option<String>,
    redactor: &Redactor,
) -> Result<()> {
    let file = saved_chats::place(grace_home, name).context("a save has a good name")?;
    let messages: Vec<Said> = sent
        .messages
        .iter()
        .map(|message| Said {
            role: match message.role {
                From::User => Role::User,
                From::Assistant => Role::Assistant,
            },
            text: redactor.redact(&message.text).into_owned(),
        })
        .collect();
    let title = redactor.summary(&sent.title, TITLE_CHARS);
    let chat = Chat {
        tool: sent.site.tool(),
        // Saves of one chat are one session, and the newest counts.
        session_id: format!(
            "{}:{}",
            sent.site.tool(),
            sent.chat_id.as_deref().unwrap_or(name)
        ),
        title: Some(title).filter(|title| !title.trim().is_empty()),
        project_path,
        url: Some(sent.url.clone()).filter(|url| redactor.redact(url) == url.as_str()),
        models: vec![],
        messages: &messages,
        fingerprints: &[],
        // The page doesn't say when it began.
        started_at: None,
        last_active_at: timefmt::format_rfc3339_ms(timefmt::now_ms()),
    };
    saved_chats::write(store, &file, &chat)?;
    Ok(())
}

/// Takes back one save. False when there's none by that name.
pub fn undo(store: &mut Store, grace_home: &Path, name: &str) -> Result<bool> {
    let Some(file) = saved_chats::place(grace_home, name) else {
        return Ok(false);
    };
    let Some(session_ref) = saved_chats::at(store, &file)? else {
        return Ok(false);
    };
    let session = store.session(session_ref)?;
    if !session.is_some_and(|session| session.tool.is_web()) {
        return Ok(false);
    }
    saved_chats::delete(store, grace_home, session_ref)
}
