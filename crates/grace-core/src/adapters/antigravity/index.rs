//! Antigravity's index of its chats, `conversation_summaries.db`. It isn't
//! complete, so the chats themselves say which there are. This adds what only
//! it knows: which chats are helpers of another one.

use super::chat::{folder_at, is_uuid};
use super::db::Snapshot;
use anyhow::Result;
use rusqlite::types::ValueRef;
use std::collections::HashMap;
use std::path::Path;

pub(super) const FILE: &str = "conversation_summaries.db";
/// The layout that Grace knows.
const VERSION: u32 = 3;
const PARENT: &str = "parent_conversation_id";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct About {
    /// Another chat's AI started it, not the person.
    pub is_helper: bool,
    pub title: Option<String>,
    pub folder: Option<String>,
}

/// What the index says of each chat: nothing when there's none. One that can't
/// be read is an error, since then nobody knows which chats are helpers.
pub(super) fn read(product: &Path) -> Result<HashMap<String, About>> {
    let path = product.join(FILE);
    match path.is_file() {
        true => about(&path),
        false => Ok(HashMap::new()),
    }
}

fn about(path: &Path) -> Result<HashMap<String, About>> {
    let db = Snapshot::of(path)?;
    let version = db.version()?;
    let mut tables = db
        .conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let tables = tables.query_map([], |row| row.get::<_, String>(0))?;
    let mut found = HashMap::new();
    for table in tables {
        let table = table?;
        if !db.has_table(&table)? {
            continue;
        }
        let quoted = table.replace('"', "\"\"");
        let mut rows = db.conn.prepare(&format!("SELECT * FROM \"{quoted}\""))?;
        let names: Vec<String> = rows.column_names().into_iter().map(Into::into).collect();
        let at = |name: &str| names.iter().position(|one| one == name);
        // The name says what it is, so it counts in a newer layout too.
        let Some(parent) = at(PARENT) else {
            continue;
        };
        let ids = ["conversation_id", "cascade_id", "id"];
        let Some(id) = ids.into_iter().find_map(at) else {
            continue;
        };
        let extra = |name| at(name).filter(|_| version == VERSION);
        let (title, folders) = (extra("title"), extra("workspace_uris"));
        let mut rows = rows.query([])?;
        while let Some(row) = rows.next()? {
            let text = |at: Option<usize>| match row.get_ref(at?).ok()? {
                ValueRef::Text(text) | ValueRef::Blob(text) => {
                    Some(String::from_utf8_lossy(text).trim().to_string())
                }
                _ => None,
            };
            let Some(id) = text(Some(id)).filter(|id| is_uuid(id)) else {
                continue;
            };
            let about = About {
                is_helper: text(Some(parent))
                    .is_some_and(|parent| !parent.is_empty() && parent != id),
                title: text(title).filter(|title| !title.is_empty()),
                folder: text(folders).and_then(|all| first_folder(&all)),
            };
            found.insert(id, about);
        }
    }
    Ok(found)
}

/// The first `file:///` address in a list of them, however it's written.
fn first_folder(addresses: &str) -> Option<String> {
    let from = addresses.find("file://")?;
    let rest = &addresses[from..];
    let ends = |c: char| c.is_control() || matches!(c, '"' | '\'' | ',' | ']' | '\u{fffd}');
    folder_at(&rest[..rest.find(ends).unwrap_or(rest.len())])
}
