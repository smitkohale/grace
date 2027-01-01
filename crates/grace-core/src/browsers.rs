//! The browsers whose extension is paired with Grace (spec §8.7), and the code
//! that pairs one.

use crate::fingerprint::sha256;
use crate::store::Store;
use crate::timefmt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

const LASTS_MS: i64 = 5 * 60_000;
const TRIES: u32 = 5;

/// The six digits that Connections shows while the person pairs a browser.
#[derive(Debug, Default)]
pub struct Pairing {
    live: Option<Live>,
}

#[derive(Debug)]
struct Live {
    digits: String,
    until_ms: i64,
    wrong: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Code {
    pub digits: String,
    pub expires_at: String,
}

impl Pairing {
    /// Shows a new code, made from a random number. An earlier one ends.
    pub fn show(&mut self, random: u32, now_ms: i64) {
        self.live = Some(Live {
            digits: format!("{:06}", random % 1_000_000),
            until_ms: now_ms + LASTS_MS,
            wrong: 0,
        });
    }

    pub fn hide(&mut self) {
        self.live = None;
    }

    pub fn code(&mut self, now_ms: i64) -> Option<Code> {
        // Also ends when the clock was set back by more than a code lasts.
        let good = |live: &Live| (0..=LASTS_MS).contains(&(live.until_ms - now_ms));
        self.live = self.live.take().filter(good);
        self.live.as_ref().map(|live| Code {
            digits: live.digits.clone(),
            expires_at: timefmt::format_rfc3339_ms(live.until_ms),
        })
    }

    /// Whether this is the code. It works once, and ends after too many wrong
    /// ones.
    pub fn take(&mut self, given: &str, now_ms: i64) -> bool {
        let Some(code) = self.code(now_ms) else {
            return false;
        };
        if code.digits == given {
            self.live = None;
            return true;
        }
        if let Some(live) = &mut self.live {
            live.wrong += 1;
            if live.wrong >= TRIES {
                self.live = None;
            }
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Browser {
    pub id: i64,
    /// "Chrome on Windows"
    pub name: String,
    /// The extension in it, as the browser names it.
    #[serde(skip)]
    pub origin: String,
    pub paired_at: String,
}

fn browser(row: &rusqlite::Row) -> rusqlite::Result<Browser> {
    Ok(Browser {
        id: row.get(0)?,
        name: row.get(1)?,
        origin: row.get(2)?,
        paired_at: row.get(3)?,
    })
}

/// The newest first.
pub fn list(store: &Store) -> Result<Vec<Browser>> {
    let mut statement = store
        .conn()
        .prepare_cached("SELECT id, name, origin, paired_at FROM browsers ORDER BY id DESC")?;
    let rows = statement.query_map([], browser)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Keeps a browser, and only the hash of its token.
pub fn add(store: &Store, user_agent: &str, origin: &str, token: &str) -> Result<()> {
    store.conn().execute(
        "INSERT INTO browsers (name, origin, token_hash, paired_at) VALUES (?1, ?2, ?3, ?4)",
        params![
            name(user_agent),
            origin,
            sha256(token.as_bytes()),
            timefmt::format_rfc3339_ms(timefmt::now_ms())
        ],
    )?;
    Ok(())
}

/// The browser with this token. Looking up its hash tells nothing by how long
/// it takes.
pub fn with_token(store: &Store, token: &str) -> Result<Option<Browser>> {
    let found = store.conn().query_row(
        "SELECT id, name, origin, paired_at FROM browsers WHERE token_hash = ?1",
        [sha256(token.as_bytes())],
        browser,
    );
    Ok(found.optional()?)
}

/// Unpairs a browser. False when it was already.
pub fn remove(store: &Store, id: i64) -> Result<bool> {
    let sql = "DELETE FROM browsers WHERE id = ?1";
    Ok(store.conn().execute(sql, [id])? > 0)
}

/// What to call a browser, from how it describes itself. Only names Grace
/// knows, never the text itself.
fn name(user_agent: &str) -> String {
    let first = |known: &[(&str, &'static str)], or| {
        let found = known.iter().find(|(part, _)| user_agent.contains(part));
        found.map_or(or, |(_, name)| *name)
    };
    // Most say they're Chrome as well, so it comes last.
    let browser = [
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("Vivaldi/", "Vivaldi"),
        ("Firefox/", "Firefox"),
        ("Chrome/", "Chrome"),
    ];
    let system = [
        ("Windows", "Windows"),
        ("CrOS", "ChromeOS"),
        ("Mac OS X", "macOS"),
        ("Linux", "Linux"),
    ];
    match (first(&browser, "A browser"), first(&system, "")) {
        (browser, "") => browser.into(),
        (browser, system) => format!("{browser} on {system}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_ends_after_five_minutes() {
        let mut pairing = Pairing::default();
        pairing.show(42, 1_000);
        assert_eq!(pairing.code(1_000).unwrap().digits, "000042");
        assert!(pairing.code(1_000 + LASTS_MS).is_some());
        assert!(!pairing.take("000042", 1_001 + LASTS_MS));
        pairing.show(7, 1_000);
        assert!(
            !pairing.take("000042", 2_000),
            "a new code ends the old one"
        );
        assert!(pairing.take("000007", 2_000));
        assert!(!pairing.take("000007", 2_000));
        pairing.show(7, LASTS_MS * 9);
        assert!(!pairing.take("000007", 1_000), "the clock was set back");
    }

    #[test]
    fn a_fifth_wrong_code_ends_it_and_a_fourth_doesnt() {
        let mut pairing = Pairing::default();
        for (wrong, works) in [(4, true), (5, false)] {
            pairing.show(7, 0);
            for _ in 0..wrong {
                assert!(!pairing.take("1", 0));
            }
            assert_eq!(pairing.take("000007", 0), works);
        }
    }

    #[test]
    fn browsers_have_names_people_know() {
        let edge = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/159.0.0.0 Safari/537.36 Edg/159.0.0.0";
        assert_eq!(name(edge), "Edge on macOS");
        assert_eq!(name("<b>curl</b>"), "A browser");
    }
}
