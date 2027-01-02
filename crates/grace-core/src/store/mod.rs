//! Grace's local database: one SQLite file in WAL mode, shared safely by the
//! app and the CLI (spec §7.5). Only redacted text is ever written.

mod migrations;

use crate::adapters::{Discovered, ParseOutcome, ParseState, ParseStats, Parsed, SessionRef};
use crate::{BoundaryKind, EventKind, TaskStatus, ToolId, paths, search, timefmt};
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, TransactionBehavior, params};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use migrations::MIGRATIONS;

/// What the store remembers about a session file between scans.
#[derive(Debug, Clone)]
pub struct StoredSession {
    pub id: i64,
    pub file_size: u64,
    pub file_mtime_ms: Option<i64>,
    pub head_hash: Option<String>,
    pub state: Option<ParseState>,
}

/// One row of the Sessions list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionRow {
    pub id: i64,
    pub tool: ToolId,
    pub session_id: String,
    pub title: Option<String>,
    pub project_path: Option<String>,
    pub project_name: Option<String>,
    pub started_at: Option<String>,
    pub last_active_at: Option<String>,
    pub turns: u32,
    pub compactions: u32,
    pub event_count: u64,
    pub version: Option<String>,
    pub entrypoint: Option<String>,
    pub models: Vec<String>,
    pub source_file: String,
    pub first_prompt: Option<String>,
    pub last_prompt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EventRow {
    pub seq: u64,
    pub kind: EventKind,
    pub label: String,
    pub line_no: u64,
    pub turn: Option<u32>,
    pub timestamp: Option<String>,
    pub model: Option<String>,
    pub summary: String,
    pub detail: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoundaryRow {
    pub kind: BoundaryKind,
    pub event_seq: u64,
    pub line_no: u64,
    pub timestamp: Option<String>,
    pub detail: Value,
}

/// A session with its context changes and one page of events.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionDetail {
    pub session: SessionRow,
    pub boundaries: Vec<BoundaryRow>,
    pub events: Vec<EventRow>,
    /// Pass as `after_seq` to get the next page; `None` when this is the last.
    pub next_after: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct SessionQuery {
    /// Matches title, prompts and project name.
    pub q: Option<String>,
    /// Exact project path.
    pub project: Option<String>,
    pub tool: Option<ToolId>,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DriftRow {
    pub tool: String,
    pub label: String,
    pub version: String,
    pub count: u64,
    pub first_seen: String,
    pub last_seen: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectRow {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub sessions: i64,
    pub last_active_at: Option<String>,
    /// Which AI the latest session was with.
    pub last_tool: Option<ToolId>,
}

/// One task in a session's latest task list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskRow {
    pub idx: u32,
    pub text: String,
    pub status: TaskStatus,
    /// Where the task last changed.
    pub line_no: u64,
    pub turn: Option<u32>,
    pub timestamp: Option<String>,
}

/// One file a session's edits changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EditRow {
    pub path: String,
    pub edits: u32,
    /// The latest edit's line.
    pub line_no: u64,
    pub turn: Option<u32>,
    pub timestamp: Option<String>,
}

/// Result of [`Store::write_session`].
#[derive(Debug, Clone, Default)]
pub struct WriteResult {
    pub events_added: u64,
    pub stats: ParseStats,
    /// The tool version the session was written with, for drift records.
    pub version: Option<String>,
}

pub struct Store {
    conn: Connection,
}

/// How long a write waits for another one to finish. Parsing one session holds
/// the write lock, and spec §11 allows up to 10 s for a 100 MB transcript.
const BUSY_TIMEOUT: Duration = Duration::from_secs(15);

/// Switches the database to WAL mode. On a new database the switch reads and
/// then writes, so SQLite reports busy at once instead of waiting; it's
/// retried here for as long as the busy timeout.
fn use_wal(conn: &Connection) -> Result<()> {
    let deadline = Instant::now() + BUSY_TIMEOUT;
    loop {
        // Returns the resulting mode ("memory" for in-memory databases).
        match conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(())) {
            Err(err)
                if err.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(25));
            }
            result => return Ok(result?),
        }
    }
}

fn refuse_newer(version: i64, known: i64) -> Result<()> {
    if version > known {
        bail!(
            "this database was made by a newer version of Grace (schema {version}, this version knows {known}); update Grace to read it"
        );
    }
    Ok(())
}

impl Store {
    /// Opens (creating if needed) the database at `path` and migrates it.
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("couldn't create {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("couldn't open the database at {}", path.display()))?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Store> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Store> {
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // SQLite waits out the busy timeout only for a connection that holds
        // no lock yet. One that has started reading and then writes is refused
        // at once, since waiting could deadlock. So every transaction asks for
        // the write lock as it begins.
        conn.set_transaction_behavior(TransactionBehavior::Immediate);
        use_wal(&conn)?;
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;")?;
        let mut store = Store { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<()> {
        let known = MIGRATIONS.len() as i64;
        let version = self.schema_version()?;
        refuse_newer(version, known)?;
        if version == known {
            return Ok(());
        }
        // Another process may be migrating the same new database. Once this
        // transaction holds the write lock, the version it reads is final, so
        // only what is still pending is applied, all at once.
        let tx = self.conn.transaction()?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        refuse_newer(version, known)?;
        if version < known {
            for sql in &MIGRATIONS[version as usize..] {
                tx.execute_batch(sql)?;
            }
            tx.pragma_update(None, "user_version", known)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// For modules that keep their own tables, such as `changes`.
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    /// The saved scan position for a session file, if it was scanned before.
    pub fn stored(&self, source_file: &str) -> Result<Option<StoredSession>> {
        let row = self
            .conn
            .query_row(
                "SELECT id, file_size, file_mtime_ms, head_hash, parse_state FROM sessions WHERE source_file = ?1",
                [source_file],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, Option<i64>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .optional()?;
        Ok(row.map(|(id, size, mtime, head, state)| StoredSession {
            id,
            file_size: u64::try_from(size).unwrap_or(0),
            file_mtime_ms: mtime,
            head_hash: head,
            // A state from an older format is simply re-parsed from the start.
            state: state.and_then(|json| serde_json::from_str(&json).ok()),
        }))
    }

    /// Writes one session's new events in a single transaction. With `reset`,
    /// existing events are dropped first. `parse` receives a writer to push
    /// items into and where the last read stopped, and returns the outcome.
    /// Another scan can have read on since this one looked, so only what's
    /// stored now says where that is.
    pub fn write_session(
        &mut self,
        session: &SessionRef,
        head_hash: Option<&str>,
        reset: bool,
        parse: impl FnOnce(&mut SessionWriter<'_>, Option<ParseState>) -> Result<ParseOutcome>,
    ) -> Result<WriteResult> {
        let source_file = session.path.to_string_lossy().into_owned();
        let tx = self.conn.transaction()?;
        let existing: Option<(i64, Option<String>)> = tx
            .query_row(
                "SELECT id, parse_state FROM sessions WHERE source_file = ?1",
                [&source_file],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let mut state = None;
        let session_ref = match existing {
            Some((id, stopped)) => {
                if reset {
                    tx.execute("DELETE FROM events WHERE session_ref = ?1", [id])?;
                    tx.execute("DELETE FROM boundaries WHERE session_ref = ?1", [id])?;
                    tx.execute("DELETE FROM blobs WHERE session_ref = ?1", [id])?;
                    tx.execute("DELETE FROM session_tasks WHERE session_ref = ?1", [id])?;
                    tx.execute("DELETE FROM session_edits WHERE session_ref = ?1", [id])?;
                    tx.execute("DELETE FROM rule_deliveries WHERE session_ref = ?1", [id])?;
                    tx.execute("DELETE FROM check_progress WHERE session_ref = ?1", [id])?;
                    tx.execute(
                        "UPDATE sessions SET event_count = 0, bad_lines = 0, parse_state = NULL WHERE id = ?1",
                        [id],
                    )?;
                } else {
                    state = stopped.and_then(|json| serde_json::from_str(&json).ok());
                }
                id
            }
            None => {
                tx.execute(
                    "INSERT INTO sessions (tool, session_id, source_file) VALUES (?1, ?2, ?3)",
                    params![session.tool.as_str(), session.session_id, source_file],
                )?;
                tx.last_insert_rowid()
            }
        };
        let next_boundary: i64 = tx.query_row(
            "SELECT COALESCE(MAX(idx) + 1, 0) FROM boundaries WHERE session_ref = ?1",
            [session_ref],
            |row| row.get(0),
        )?;

        let mut writer = SessionWriter {
            conn: &tx,
            session_ref,
            next_boundary,
            events_added: 0,
        };
        let outcome = parse(&mut writer, state)?;
        let events_added = writer.events_added;

        let info = &outcome.state.info;
        let project_id = match info.project_path.as_deref() {
            Some(path) => Some(upsert_project(&tx, path)?),
            None => None,
        };
        tx.execute(
            "UPDATE sessions SET
                session_id = ?2, project_id = ?3, title = ?4, first_prompt = ?5, last_prompt = ?6,
                version = ?7, entrypoint = ?8, git_branch = ?9, models = ?10, started_at = ?11,
                last_active_at = ?12, turns = ?13, compactions = ?14,
                event_count = event_count + ?15, bad_lines = bad_lines + ?16,
                file_size = ?17, file_mtime_ms = ?18, head_hash = ?19, parse_state = ?20, scanned_at = ?21
             WHERE id = ?1",
            params![
                session_ref,
                info.session_id,
                project_id,
                info.title,
                info.first_prompt,
                info.last_prompt,
                info.version,
                info.entrypoint,
                info.git_branch,
                serde_json::to_string(&info.models)?,
                info.started_at,
                info.last_active_at,
                info.turns,
                info.compactions,
                events_added as i64,
                outcome.stats.bad_lines as i64,
                session.size as i64,
                session.mtime_ms,
                head_hash,
                serde_json::to_string(&outcome.state)?,
                timefmt::now_rfc3339(),
            ],
        )?;
        tx.commit()?;
        Ok(WriteResult {
            events_added,
            version: outcome.state.info.version.clone(),
            stats: outcome.stats,
        })
    }

    /// A session's task list as the agent last left it, in list order.
    pub fn session_tasks(&self, session_ref: i64) -> Result<Vec<TaskRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT idx, text, status, line_no, turn, ts FROM session_tasks
             WHERE session_ref = ?1 ORDER BY idx",
        )?;
        let rows = stmt.query_map([session_ref], |row| {
            let status: String = row.get(2)?;
            Ok(TaskRow {
                idx: row.get(0)?,
                text: row.get(1)?,
                status: TaskStatus::parse(&status).unwrap_or(TaskStatus::Pending),
                line_no: row.get::<_, i64>(3)? as u64,
                turn: row.get(4)?,
                timestamp: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The files a session's edits changed, most recently edited first.
    pub fn session_edits(&self, session_ref: i64) -> Result<Vec<EditRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT path, edits, line_no, turn, ts FROM session_edits
             WHERE session_ref = ?1 ORDER BY line_no DESC",
        )?;
        let rows = stmt.query_map([session_ref], |row| {
            Ok(EditRow {
                path: row.get(0)?,
                edits: row.get(1)?,
                line_no: row.get::<_, i64>(2)? as u64,
                turn: row.get(3)?,
                timestamp: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Sessions, most recently active first. One that moved to another folder
    /// can leave older copies of its transcript behind, so each is listed
    /// once, by its latest copy: in `query.project` when there is one.
    pub fn list_sessions(&self, query: &SessionQuery) -> Result<Vec<SessionRow>> {
        let pattern = query
            .q
            .as_deref()
            .filter(|q| !q.trim().is_empty())
            .map(like_pattern);
        let limit = if query.limit == 0 { 100 } else { query.limit };
        let sql = format!(
            "{SESSION_SELECT}
             WHERE (?1 IS NULL OR s.title LIKE ?1 ESCAPE '\\' OR s.first_prompt LIKE ?1 ESCAPE '\\'
                    OR s.last_prompt LIKE ?1 ESCAPE '\\' OR p.name LIKE ?1 ESCAPE '\\')
               AND (?2 IS NULL OR p.path = ?2)
               AND (?4 IS NULL OR s.tool = ?4)
               AND NOT EXISTS (
                   SELECT 1 FROM sessions newer
                   WHERE newer.session_id = s.session_id AND newer.id != s.id
                     AND (?2 IS NULL OR newer.project_id = s.project_id)
                     AND (newer.last_active_at > s.last_active_at
                          OR (newer.last_active_at = s.last_active_at AND newer.id > s.id)))
             ORDER BY s.last_active_at DESC NULLS LAST, s.id DESC
             LIMIT ?3"
        );
        let tool = query.tool.map(ToolId::as_str);
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params![pattern, query.project, limit, tool], session_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// One session, by Grace's number for it.
    pub fn session(&self, id: i64) -> Result<Option<SessionRow>> {
        Ok(self
            .conn
            .query_row(
                &format!("{SESSION_SELECT} WHERE s.id = ?1"),
                [id],
                session_row,
            )
            .optional()?)
    }

    /// Projects Grace has seen sessions for, most recently active first.
    pub fn list_projects(&self) -> Result<Vec<ProjectRow>> {
        let mut statement = self.conn.prepare(&format!(
            "{PROJECT_SELECT} GROUP BY p.id ORDER BY MAX(s.last_active_at) DESC, p.name"
        ))?;
        let rows = statement.query_map([], project_row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn project(&self, id: i64) -> Result<Option<ProjectRow>> {
        Ok(self
            .conn
            .query_row(
                &format!("{PROJECT_SELECT} WHERE p.id = ?1 GROUP BY p.id"),
                [id],
                project_row,
            )
            .optional()?)
    }

    /// When an AI last worked in the project. A chat saved from a web page is no
    /// work there: it has no tasks, and no rules reach it.
    pub fn last_worked(&self, project_id: i64) -> Result<Option<String>> {
        let web = ToolId::ALL.iter().filter(|tool| tool.is_web());
        let web: Vec<String> = web.map(|tool| format!("'{}'", tool.as_str())).collect();
        let sql = format!(
            "SELECT MAX(last_active_at) FROM sessions WHERE project_id = ?1 AND tool NOT IN ({})",
            web.join(", ")
        );
        let mut statement = self.conn.prepare_cached(&sql)?;
        Ok(statement.query_row([project_id], |row| row.get(0))?)
    }

    /// A session with its context changes and up to `limit` events after `after_seq`.
    pub fn session_detail(
        &self,
        id: i64,
        after_seq: Option<u64>,
        limit: u32,
    ) -> Result<Option<SessionDetail>> {
        let Some(session) = self.session(id)? else {
            return Ok(None);
        };

        let mut stmt = self.conn.prepare(
            "SELECT kind, event_seq, line_no, ts, detail FROM boundaries WHERE session_ref = ?1 ORDER BY idx",
        )?;
        let boundaries = stmt
            .query_map([id], |row| {
                Ok(BoundaryRow {
                    kind: BoundaryKind::parse(&row.get::<_, String>(0)?)
                        .unwrap_or(BoundaryKind::SessionStart),
                    event_seq: row.get::<_, i64>(1)? as u64,
                    line_no: row.get::<_, i64>(2)? as u64,
                    timestamp: row.get(3)?,
                    detail: json_column(row, 4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let limit = limit.clamp(1, 1_000);
        let after = after_seq.map_or(-1, |seq| seq as i64);
        let mut stmt = self.conn.prepare(
            "SELECT seq, kind, label, line_no, turn, ts, model, summary, detail FROM events
             WHERE session_ref = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
        )?;
        let mut events = stmt
            .query_map(params![id, after, i64::from(limit) + 1], |row| {
                Ok(EventRow {
                    seq: row.get::<_, i64>(0)? as u64,
                    kind: EventKind::parse(&row.get::<_, String>(1)?).unwrap_or(EventKind::Unknown),
                    label: row.get(2)?,
                    line_no: row.get::<_, i64>(3)? as u64,
                    turn: row.get(4)?,
                    timestamp: row.get(5)?,
                    model: row.get(6)?,
                    summary: row.get(7)?,
                    detail: json_column(row, 8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let next_after = if events.len() > limit as usize {
            events.truncate(limit as usize);
            events.last().map(|event| event.seq)
        } else {
            None
        };
        Ok(Some(SessionDetail {
            session,
            boundaries,
            events,
            next_after,
        }))
    }

    /// The last event before a transcript line: pass it as `after_seq` to
    /// start a page at that line. `None` when the line is the first.
    pub fn last_event_before_line(&self, id: i64, line_no: u64) -> Result<Option<u64>> {
        let seq: Option<i64> = self.conn.query_row(
            "SELECT MAX(seq) FROM events WHERE session_ref = ?1 AND line_no < ?2",
            params![id, line_no as i64],
            |row| row.get(0),
        )?;
        Ok(seq.map(|seq| seq as u64))
    }

    /// Takes over the new place of each session whose file moved, as when
    /// Codex archives a chat, so it stays the same session here.
    pub fn follow_moved(&mut self, tool: ToolId, present: &[SessionRef]) -> Result<()> {
        let files = self.source_files(tool)?;
        let mut known: HashSet<String> = files.iter().map(|file| file.path.clone()).collect();
        let place = |session: &SessionRef| session.path.to_string_lossy().into_owned();
        let places: HashSet<String> = present.iter().map(place).collect();
        let tx = self.conn.transaction()?;
        for file in files.iter().filter(|file| !places.contains(&file.path)) {
            let copies = present
                .iter()
                .filter(|session| session.session_id == file.session_id);
            let Some(now) = copies.map(place).find(|place| !known.contains(place)) else {
                continue;
            };
            for table in [
                "sessions SET source_file = ?2 WHERE id",
                "incidents SET source_file = ?2 WHERE session_ref",
            ] {
                tx.execute(
                    &format!("UPDATE {table} = ?1"),
                    params![file.session_ref, now],
                )?;
            }
            known.insert(now);
        }
        Ok(tx.commit()?)
    }

    /// Drops sessions of `tool` whose files are gone: not in `found`, nor in
    /// a folder that couldn't be listed, where they may still be. One the tool
    /// compressed isn't gone either.
    pub fn remove_missing(&mut self, tool: ToolId, found: &Discovered) -> Result<u64> {
        let present: HashSet<_> = found
            .sessions
            .iter()
            .map(|session| session.path.to_string_lossy())
            .collect();
        let mut gone = self.source_files(tool)?;
        gone.retain(|file| {
            !present.contains(file.path.as_str())
                && !found.compressed.contains(&file.session_id)
                && !found
                    .unlisted
                    .iter()
                    .any(|unlisted| inside(&file.path, &unlisted.folder))
        });
        let tx = self.conn.transaction()?;
        for file in &gone {
            tx.execute("DELETE FROM sessions WHERE id = ?1", [file.session_ref])?;
        }
        tx.commit()?;
        Ok(gone.len() as u64)
    }

    /// Whether any session of `tool` was read from a file in `folder`.
    pub fn has_sessions_in(&self, tool: ToolId, folder: &Path) -> Result<bool> {
        let files = self.source_files(tool)?;
        Ok(files.iter().any(|file| inside(&file.path, folder)))
    }

    /// The file each session of `tool` was read from.
    fn source_files(&self, tool: ToolId) -> Result<Vec<SourceFile>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, session_id, source_file FROM sessions WHERE tool = ?1")?;
        let files = stmt.query_map([tool.as_str()], |row| {
            Ok(SourceFile {
                session_ref: row.get(0)?,
                session_id: row.get(1)?,
                path: row.get(2)?,
            })
        })?;
        Ok(files.collect::<rusqlite::Result<_>>()?)
    }

    /// Drops projects without sessions: their transcripts are gone, or the
    /// sessions moved to another folder.
    pub fn remove_empty_projects(&self) -> Result<()> {
        self.conn.execute(
            "DELETE FROM projects WHERE id NOT IN (SELECT project_id FROM sessions WHERE project_id IS NOT NULL)",
            [],
        )?;
        Ok(())
    }

    /// Counts entry types an adapter didn't recognize (format drift).
    pub fn record_drift(
        &self,
        tool: ToolId,
        version: Option<&str>,
        unknown: &BTreeMap<String, u64>,
    ) -> Result<()> {
        if unknown.is_empty() {
            return Ok(());
        }
        let now = timefmt::now_rfc3339();
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO drift (tool, label, version, count, first_seen, last_seen) VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(tool, label, version) DO UPDATE SET count = count + excluded.count, last_seen = excluded.last_seen",
        )?;
        for (label, count) in unknown {
            stmt.execute(params![
                tool.as_str(),
                label,
                version.unwrap_or(""),
                *count as i64,
                now
            ])?;
        }
        Ok(())
    }

    pub fn drift(&self) -> Result<Vec<DriftRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT tool, label, version, count, first_seen, last_seen FROM drift ORDER BY count DESC, label",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(DriftRow {
                    tool: row.get(0)?,
                    label: row.get(1)?,
                    version: row.get(2)?,
                    count: row.get::<_, i64>(3)? as u64,
                    first_seen: row.get(4)?,
                    last_seen: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

struct SourceFile {
    session_ref: i64,
    session_id: String,
    path: String,
}

/// Receives one session's parsed items inside [`Store::write_session`].
pub struct SessionWriter<'a> {
    conn: &'a Connection,
    session_ref: i64,
    next_boundary: i64,
    events_added: u64,
}

impl SessionWriter<'_> {
    pub fn push(&mut self, item: Parsed) -> Result<()> {
        match item {
            Parsed::Event(event) => {
                self.conn
                    .prepare_cached(
                        "INSERT OR REPLACE INTO events
                         (session_ref, seq, kind, label, line_no, turn, ts, uuid, parent_uuid, model, summary, detail)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    )?
                    .execute(params![
                        self.session_ref,
                        event.seq as i64,
                        event.kind.as_str(),
                        event.label,
                        event.line_no as i64,
                        event.turn,
                        event.timestamp,
                        event.uuid,
                        event.parent_uuid,
                        event.model,
                        event.summary,
                        event.detail.to_string(),
                    ])?;
                if search::findable(&event) {
                    self.words(event.seq, &event.summary)?;
                }
                self.events_added += 1;
            }
            Parsed::Boundary(boundary) => {
                self.conn
                    .prepare_cached(
                        "INSERT OR REPLACE INTO boundaries (session_ref, idx, kind, event_seq, line_no, ts, detail)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    )?
                    .execute(params![
                        self.session_ref,
                        self.next_boundary,
                        boundary.kind.as_str(),
                        boundary.event_seq as i64,
                        boundary.line_no as i64,
                        boundary.timestamp,
                        boundary.detail.to_string(),
                    ])?;
                self.next_boundary += 1;
            }
            Parsed::Blob(blob) => {
                self.conn
                    .prepare_cached(
                        "INSERT OR IGNORE INTO blobs (session_ref, hash, line_no, offset) VALUES (?1, ?2, ?3, ?4)",
                    )?
                    .execute(params![
                        self.session_ref,
                        blob.hash,
                        blob.line_no as i64,
                        blob.offset as i64,
                    ])?;
            }
            Parsed::Tasks(tasks) => {
                // Each list is the whole list, so it replaces the last one.
                self.conn
                    .prepare_cached("DELETE FROM session_tasks WHERE session_ref = ?1")?
                    .execute([self.session_ref])?;
                let mut insert = self.conn.prepare_cached(
                    "INSERT INTO session_tasks (session_ref, idx, text, status, line_no, turn, ts)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )?;
                for (idx, task) in tasks.iter().enumerate() {
                    insert.execute(params![
                        self.session_ref,
                        idx as i64,
                        task.text,
                        task.status.as_str(),
                        task.line_no as i64,
                        task.turn,
                        task.timestamp,
                    ])?;
                }
            }
            Parsed::Edit(edit) => {
                self.conn
                    .prepare_cached(
                        "INSERT INTO session_edits (session_ref, path, edits, line_no, turn, ts)
                         VALUES (?1, ?2, 1, ?3, ?4, ?5)
                         ON CONFLICT (session_ref, path) DO UPDATE SET
                            edits = edits + 1, line_no = excluded.line_no,
                            turn = excluded.turn, ts = excluded.ts",
                    )?
                    .execute(params![
                        self.session_ref,
                        edit.path,
                        edit.line_no as i64,
                        edit.turn,
                        edit.timestamp,
                    ])?;
            }
            Parsed::Words { seq, text } => self.words(seq, &text)?,
        }
        Ok(())
    }

    /// What search finds this event by, in place of what it had.
    fn words(&self, seq: u64, words: &str) -> Result<()> {
        self.conn
            .prepare_cached("INSERT OR REPLACE INTO event_words (rowid, words) VALUES (?1, ?2)")?
            .execute(params![search::row(self.session_ref, seq), words])?;
        Ok(())
    }
}

/// With a single MAX, SQLite takes the other columns from that row, so the tool
/// is the latest session's.
const PROJECT_SELECT: &str =
    "SELECT p.id, p.path, p.name, COUNT(DISTINCT s.session_id), MAX(s.last_active_at), s.tool
     FROM projects p LEFT JOIN sessions s ON s.project_id = p.id";

fn project_row(row: &Row<'_>) -> rusqlite::Result<ProjectRow> {
    let tool: Option<String> = row.get(5)?;
    Ok(ProjectRow {
        id: row.get(0)?,
        path: row.get(1)?,
        name: row.get(2)?,
        sessions: row.get(3)?,
        last_active_at: row.get(4)?,
        last_tool: tool.as_deref().and_then(ToolId::parse),
    })
}

const SESSION_SELECT: &str =
    "SELECT s.id, s.tool, s.session_id, s.title, p.path, p.name, s.started_at,
        s.last_active_at, s.turns, s.compactions, s.event_count, s.version, s.entrypoint, s.models,
        s.source_file, s.first_prompt, s.last_prompt
     FROM sessions s LEFT JOIN projects p ON p.id = s.project_id";

fn session_row(row: &Row<'_>) -> rusqlite::Result<SessionRow> {
    let tool: String = row.get(1)?;
    let models: String = row.get(13)?;
    Ok(SessionRow {
        id: row.get(0)?,
        tool: ToolId::parse(&tool).unwrap_or(ToolId::ClaudeCode),
        session_id: row.get(2)?,
        title: row.get(3)?,
        project_path: row.get(4)?,
        project_name: row.get(5)?,
        started_at: row.get(6)?,
        last_active_at: row.get(7)?,
        turns: row.get(8)?,
        compactions: row.get(9)?,
        event_count: row.get::<_, i64>(10)? as u64,
        version: row.get(11)?,
        entrypoint: row.get(12)?,
        models: serde_json::from_str(&models).unwrap_or_default(),
        source_file: row.get(14)?,
        first_prompt: row.get(15)?,
        last_prompt: row.get(16)?,
    })
}

/// Whether a stored file's path is `folder` or in it.
fn inside(file: &str, folder: &Path) -> bool {
    paths::relative_to(file, &folder.to_string_lossy()).is_some()
}

fn json_column(row: &Row<'_>, index: usize) -> rusqlite::Result<Value> {
    let text: String = row.get(index)?;
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}

/// `%text%` for LIKE, with `%`, `_` and `\` escaped.
fn like_pattern(text: &str) -> String {
    let escaped = text
        .trim()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// The project's display name: the last folder of its path.
pub fn project_name(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
        .to_string()
}

/// The project in this folder. Tools spell the same folder differently, so
/// one Grace knows already keeps its first spelling.
fn upsert_project(conn: &Connection, path: &str) -> Result<i64> {
    let path = &paths::capital_drive(path);
    let folder = paths::folder_key(path);
    let mut stmt = conn.prepare_cached("SELECT id, path FROM projects ORDER BY id")?;
    let known = stmt.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
    for project in known {
        let (id, path) = project?;
        if paths::folder_key(&path) == folder {
            return Ok(id);
        }
    }
    Ok(conn.query_row(
        "INSERT INTO projects (path, name) VALUES (?1, ?2)
         ON CONFLICT(path) DO UPDATE SET name = excluded.name RETURNING id",
        params![path, project_name(path)],
        |row| row.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_names() {
        assert_eq!(
            project_name(r"C:\Users\Test User\Projects\Maple & Moss"),
            "Maple & Moss"
        );
        assert_eq!(project_name("/home/test/api/"), "api");
        assert_eq!(like_pattern("50%_off"), r"%50\%\_off%");
    }

    /// Every table and index, as SQLite keeps them.
    fn schema(conn: &Connection) -> Vec<(String, String)> {
        let mut query = conn
            .prepare("SELECT name, COALESCE(sql, '') FROM sqlite_schema ORDER BY name")
            .unwrap();
        let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        rows.unwrap().map(Result::unwrap).collect()
    }

    #[test]
    fn a_database_from_m5_or_m7_goes_up_to_the_newest_and_keeps_what_it_had() {
        for from in [10, 12, 13] {
            goes_up(from);
        }
    }

    fn goes_up(from: usize) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grace.db");
        let old = Connection::open(&path).unwrap();
        for sql in &MIGRATIONS[..from] {
            old.execute_batch(sql).unwrap();
        }
        old.execute_batch(
            "INSERT INTO projects (id, path, name) VALUES (7, '/home/test/shop', 'shop');
             INSERT INTO sessions (id, tool, session_id, source_file, project_id)
                 VALUES (3, 'claude_code', 's1', '/home/test/s1.jsonl', 7);",
        )
        .unwrap();
        old.pragma_update(None, "user_version", from as i64)
            .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len() as i64);
        let kept: (String, String) = store
            .conn
            .query_row(
                "SELECT s.session_id, p.name FROM sessions s JOIN projects p ON p.id = s.project_id",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(kept, ("s1".to_string(), "shop".to_string()));

        // What M6, M7 and M8 each added is there, as in a new database.
        let schema = schema(&store.conn);
        for table in [
            "profile",
            "proxy_requests",
            "browsers",
            "memory_findings",
            "quick_checks",
            "moment_runs",
            "moments",
            "saved_tests",
        ] {
            assert!(schema.iter().any(|(name, _)| name == table), "{table}");
        }
        assert_eq!(schema, self::schema(&Store::open_in_memory().unwrap().conn));
    }
}
