//! Tasks (spec §8.4): each session's task list as its agent left it, next
//! to the tasks people add themselves. Your tasks stay in Grace's database
//! on this computer; nothing is written into the project.

use crate::resume::Cite;
use crate::store::Store;
use crate::{Redactor, TaskStatus, ToolId, timefmt};
use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

/// Sessions whose task lists show: those active in the 30 days up to the
/// project's last session.
pub const LIST_DAYS: i64 = 30;
/// The longest task Grace keeps, in characters.
pub const TASK_CHARS: usize = 500;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// A task someone added in Grace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UserTask {
    pub id: i64,
    pub project_path: String,
    pub text: String,
    pub created_at: String,
    pub done_at: Option<String>,
}

/// A session's task list, as its agent last left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionTasks {
    pub session_ref: i64,
    pub session_id: String,
    pub tool: ToolId,
    pub title: Option<String>,
    pub last_active_at: Option<String>,
    pub tasks: Vec<SessionTask>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionTask {
    pub text: String,
    pub status: TaskStatus,
    /// Where the task last changed.
    pub at: Cite,
}

/// One project's tasks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskList {
    /// Open first, in the order they were added, then done, latest first.
    pub yours: Vec<UserTask>,
    /// Newest session first.
    pub sessions: Vec<SessionTasks>,
}

/// The project's tasks: yours, and the task lists of its sessions active in
/// the [`LIST_DAYS`] up to the last work in it. When a session's transcript has
/// several copies, only the latest counts.
pub fn list(store: &Store, project_path: &str) -> Result<TaskList> {
    let mut yours = user_tasks(store, project_path, false)?;
    yours.sort_by(|a, b| match (&a.done_at, &b.done_at) {
        (None, None) => a.id.cmp(&b.id),
        (None, Some(_)) => std::cmp::Ordering::Less,
        (Some(_), None) => std::cmp::Ordering::Greater,
        (Some(x), Some(y)) => y.cmp(x).then(b.id.cmp(&a.id)),
    });
    Ok(TaskList {
        yours,
        sessions: session_lists(store, project_path)?,
    })
}

/// Your open tasks in the project, in the order they were added.
pub fn open(store: &Store, project_path: &str) -> Result<Vec<UserTask>> {
    user_tasks(store, project_path, true)
}

/// Adds a task, on one line and redacted.
pub fn add(store: &Store, project_path: &str, text: &str) -> Result<UserTask> {
    let text = Redactor::default().summary(text.trim(), TASK_CHARS);
    if text.trim().is_empty() {
        bail!("Write the task first.");
    }
    store.conn().execute(
        "INSERT INTO user_tasks (project_path, text, created_at) VALUES (?1, ?2, ?3)",
        params![project_path, text, timefmt::now_rfc3339()],
    )?;
    let id = store.conn().last_insert_rowid();
    Ok(get(store, id)?.expect("just added"))
}

/// Marks a task done, or not done. `None` when there's no such task.
pub fn set_done(store: &Store, id: i64, done: bool) -> Result<Option<UserTask>> {
    let done_at = done.then(timefmt::now_rfc3339);
    let changed = store.conn().execute(
        "UPDATE user_tasks SET done_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
        params![id, done_at],
    )?;
    match changed {
        0 => Ok(None),
        _ => get(store, id),
    }
}

/// Gives a task new words, on one line and redacted. `None` when there's no
/// such task.
pub fn edit(store: &Store, id: i64, text: &str) -> Result<Option<UserTask>> {
    let text = Redactor::default().summary(text.trim(), TASK_CHARS);
    if text.trim().is_empty() {
        bail!("Write the task first.");
    }
    let changed = store.conn().execute(
        "UPDATE user_tasks SET text = ?2 WHERE id = ?1 AND deleted_at IS NULL",
        params![id, text],
    )?;
    match changed {
        0 => Ok(None),
        _ => get(store, id),
    }
}

/// Deletes a task, keeping it so Undo can bring it back. Returns it.
pub fn delete(store: &Store, id: i64) -> Result<Option<UserTask>> {
    let task = get(store, id)?;
    if task.is_some() {
        store.conn().execute(
            "UPDATE user_tasks SET deleted_at = ?2 WHERE id = ?1",
            params![id, timefmt::now_rfc3339()],
        )?;
    }
    Ok(task)
}

/// Brings a deleted task back.
pub fn restore(store: &Store, id: i64) -> Result<Option<UserTask>> {
    let changed = store.conn().execute(
        "UPDATE user_tasks SET deleted_at = NULL WHERE id = ?1",
        [id],
    )?;
    match changed {
        0 => Ok(None),
        _ => get(store, id),
    }
}

/// A task that isn't deleted.
pub fn get(store: &Store, id: i64) -> Result<Option<UserTask>> {
    Ok(store
        .conn()
        .query_row(
            "SELECT id, project_path, text, created_at, done_at FROM user_tasks
             WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            user_task,
        )
        .optional()?)
}

fn user_task(row: &rusqlite::Row<'_>) -> rusqlite::Result<UserTask> {
    Ok(UserTask {
        id: row.get(0)?,
        project_path: row.get(1)?,
        text: row.get(2)?,
        created_at: row.get(3)?,
        done_at: row.get(4)?,
    })
}

fn user_tasks(store: &Store, project_path: &str, open_only: bool) -> Result<Vec<UserTask>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT id, project_path, text, created_at, done_at FROM user_tasks
         WHERE project_path = ?1 AND deleted_at IS NULL AND (?2 = 0 OR done_at IS NULL)
         ORDER BY id",
    )?;
    let tasks = statement
        .query_map(params![project_path, open_only], user_task)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(tasks)
}

fn session_lists(store: &Store, project_path: &str) -> Result<Vec<SessionTasks>> {
    let conn = store.conn();
    let sql = "SELECT id FROM projects WHERE path = ?1";
    let project: Option<i64> = conn
        .query_row(sql, [project_path], |row| row.get(0))
        .optional()?;
    let last = project.map(|id| store.last_worked(id)).transpose()?;
    let Some(last) = last
        .flatten()
        .as_deref()
        .and_then(timefmt::parse_rfc3339_ms)
    else {
        return Ok(Vec::new());
    };
    let from = timefmt::format_rfc3339_ms(last - LIST_DAYS * DAY_MS);
    let mut statement = conn.prepare_cached(
        "SELECT s.id, s.session_id, s.tool, s.title, s.last_active_at,
                t.text, t.status, t.line_no, t.turn
         FROM session_tasks t
         JOIN latest_sessions s ON s.id = t.session_ref
         JOIN projects p ON p.id = s.project_id
         WHERE p.path = ?1 AND s.last_active_at >= ?2
         ORDER BY s.last_active_at DESC, s.id DESC, t.idx",
    )?;
    let mut rows = statement.query(params![project_path, from])?;
    let mut lists: Vec<SessionTasks> = Vec::new();
    while let Some(row) = rows.next()? {
        let session_ref: i64 = row.get(0)?;
        if lists
            .last()
            .is_none_or(|list| list.session_ref != session_ref)
        {
            let tool: String = row.get(2)?;
            lists.push(SessionTasks {
                session_ref,
                session_id: row.get(1)?,
                tool: ToolId::parse(&tool).unwrap_or(ToolId::ClaudeCode),
                title: row.get(3)?,
                last_active_at: row.get(4)?,
                tasks: Vec::new(),
            });
        }
        let status: String = row.get(6)?;
        lists.last_mut().expect("pushed").tasks.push(SessionTask {
            text: row.get(5)?,
            status: TaskStatus::parse(&status).unwrap_or(TaskStatus::Pending),
            at: Cite {
                session_ref,
                line_no: row.get::<_, i64>(7)? as u64,
                turn: row.get(8)?,
            },
        });
    }
    Ok(lists)
}
