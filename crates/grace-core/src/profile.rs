//! What the person lets Grace say about them (spec §8.7). It goes into every
//! context pack as they approved it, and nowhere else.

use crate::store::Store;
use crate::{Redactor, timefmt};
use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

/// The longest profile, in characters. More would leave little room for the
/// project in a small pack.
pub const MOST_CHARS: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Profile {
    /// Redacted.
    pub text: String,
    pub approved_at: String,
}

/// The profile the person approved, if there is one.
pub fn get(store: &Store) -> Result<Option<Profile>> {
    let profile = store
        .conn()
        .query_row("SELECT text, approved_at FROM profile", [], |row| {
            Ok(Profile {
                text: row.get(0)?,
                approved_at: row.get(1)?,
            })
        })
        .optional()?;
    Ok(profile)
}

/// Keeps what the person approved, in place of what was there. Empty text
/// takes it away.
pub fn set(store: &Store, text: &str) -> Result<Option<Profile>> {
    let text = Redactor::default().redact(text.trim()).into_owned();
    if text.chars().count() > MOST_CHARS {
        bail!("A profile can have 2,000 characters at most.");
    }
    if text.is_empty() {
        store.conn().execute("DELETE FROM profile", [])?;
    } else {
        store.conn().execute(
            "INSERT OR REPLACE INTO profile (id, text, approved_at) VALUES (1, ?1, ?2)",
            params![text, timefmt::now_rfc3339()],
        )?;
    }
    get(store)
}
