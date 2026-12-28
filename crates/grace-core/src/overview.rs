//! A project's Overview (spec §8.4): the last [`OVERVIEW_DAYS`] as a
//! timeline of sessions, context changes, problems, decisions and tasks,
//! newest first. Each item points at where it came from (R11).

use crate::incidents;
use crate::keep::Keep;
use crate::resume::{Cite, ProjectRef};
use crate::store::{ProjectRow, Store};
use crate::{BoundaryKind, TaskStatus, ToolId, timefmt};
use anyhow::Result;
use rusqlite::params;
use serde::Serialize;
use std::path::Path;

pub const OVERVIEW_DAYS: i64 = 7;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Overview {
    pub project: ProjectRef,
    /// The timeline's start.
    pub from: String,
    /// Newest first.
    pub items: Vec<TimelineItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TimelineItem {
    /// When it happened. A decision has only its day: `2026-12-15`.
    pub at: String,
    #[serde(flatten)]
    pub what: Happened,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Happened {
    /// A session, at the time it was last active.
    Session {
        session_ref: i64,
        tool: ToolId,
        title: Option<String>,
        last_prompt: Option<String>,
    },
    /// The session's start is the session itself.
    ContextChange {
        change: BoundaryKind,
        source: Cite,
    },
    Problem {
        incident_id: i64,
        rule_id: String,
        rule_text: String,
    },
    Decision {
        id: String,
        text: String,
    },
    /// You added a task.
    TaskAdded {
        task_id: i64,
        text: String,
    },
    /// An agent finished a task, at the line that says so; with no source,
    /// you finished one of yours.
    TaskDone {
        text: String,
        source: Option<Cite>,
    },
}

/// The project's last [`OVERVIEW_DAYS`] up to `now_ms`; `None` when there's
/// no such project.
pub fn overview(store: &Store, project_id: i64, now_ms: i64) -> Result<Option<Overview>> {
    let Some(project) = store.project(project_id)? else {
        return Ok(None);
    };
    let from = timefmt::format_rfc3339_ms(now_ms - OVERVIEW_DAYS * DAY_MS);
    let mut items = sessions(store, &project, &from)?;
    items.extend(context_changes(store, &project, &from)?);
    items.extend(finished_by_agents(store, &project, &from)?);
    items.extend(your_tasks(store, &project, &from)?);
    for incident in incidents::list(store, Some(&project.path))? {
        if incident.opened_at >= from {
            items.push(TimelineItem {
                at: incident.opened_at,
                what: Happened::Problem {
                    incident_id: incident.id,
                    rule_id: incident.rule_id,
                    rule_text: incident.rule_text,
                },
            });
        }
    }
    items.extend(decisions(&project, &from[..10]));
    // As text, a time sorts after its own day, so a day's decisions come last.
    items.sort_by(|a, b| b.at.cmp(&a.at));
    Ok(Some(Overview {
        project: ProjectRef {
            id: project.id,
            name: project.name,
            path: project.path,
        },
        from,
        items,
    }))
}

fn sessions(store: &Store, project: &ProjectRow, from: &str) -> Result<Vec<TimelineItem>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT id, tool, title, last_prompt, last_active_at FROM project_sessions
         WHERE project_id = ?1 AND last_active_at >= ?2",
    )?;
    let items = statement
        .query_map(params![project.id, from], |row| {
            Ok(TimelineItem {
                at: row.get(4)?,
                what: Happened::Session {
                    session_ref: row.get(0)?,
                    tool: ToolId::parse(&row.get::<_, String>(1)?).unwrap_or(ToolId::ClaudeCode),
                    title: row.get(2)?,
                    last_prompt: row.get(3)?,
                },
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(items)
}

fn context_changes(store: &Store, project: &ProjectRow, from: &str) -> Result<Vec<TimelineItem>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT b.session_ref, b.line_no, b.kind, b.ts
         FROM boundaries b JOIN project_sessions s ON s.id = b.session_ref
         WHERE s.project_id = ?1 AND b.ts >= ?2 AND b.kind != 'session_start'
         ORDER BY b.ts DESC, b.idx DESC",
    )?;
    let rows = statement
        .query_map(params![project.id, from], |row| {
            let source = Cite {
                session_ref: row.get(0)?,
                line_no: row.get::<_, i64>(1)? as u64,
                turn: None,
            };
            Ok((row.get::<_, String>(2)?, source, row.get(3)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(kind, source, at)| {
            let change = BoundaryKind::parse(&kind)?;
            Some(TimelineItem {
                at,
                what: Happened::ContextChange { change, source },
            })
        })
        .collect())
}

fn finished_by_agents(
    store: &Store,
    project: &ProjectRow,
    from: &str,
) -> Result<Vec<TimelineItem>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT t.session_ref, t.line_no, t.turn, t.text, t.ts
         FROM session_tasks t JOIN project_sessions s ON s.id = t.session_ref
         WHERE s.project_id = ?1 AND t.ts >= ?2 AND t.status = ?3
         ORDER BY t.ts DESC, t.idx DESC",
    )?;
    let done = TaskStatus::Completed.as_str();
    let items = statement
        .query_map(params![project.id, from, done], |row| {
            Ok(TimelineItem {
                at: row.get(4)?,
                what: Happened::TaskDone {
                    text: row.get(3)?,
                    source: Some(Cite {
                        session_ref: row.get(0)?,
                        line_no: row.get::<_, i64>(1)? as u64,
                        turn: row.get(2)?,
                    }),
                },
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(items)
}

fn your_tasks(store: &Store, project: &ProjectRow, from: &str) -> Result<Vec<TimelineItem>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT id, text, created_at, done_at FROM user_tasks
         WHERE project_path = ?1 AND deleted_at IS NULL",
    )?;
    let rows = statement
        .query_map([&project.path], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut items = Vec::new();
    for (task_id, text, created_at, done_at) in rows {
        if let Some(at) = done_at.filter(|at| at.as_str() >= from) {
            let text = text.clone();
            let what = Happened::TaskDone { text, source: None };
            items.push(TimelineItem { at, what });
        }
        if created_at.as_str() >= from {
            let what = Happened::TaskAdded { task_id, text };
            items.push(TimelineItem {
                at: created_at,
                what,
            });
        }
    }
    Ok(items)
}

/// The decisions since `from_day`. A project whose rules file can't be read
/// shows none here: its Rules tab has the message.
fn decisions(project: &ProjectRow, from_day: &str) -> Vec<TimelineItem> {
    let keep = Keep::load(Path::new(&project.path)).ok().flatten();
    let decisions = keep.and_then(|keep| keep.decisions().ok());
    decisions
        .unwrap_or_default()
        .into_iter()
        .filter_map(|decision| {
            let day = decision.date?.get(..10)?.to_string();
            (day.as_str() >= from_day).then_some(TimelineItem {
                at: day,
                what: Happened::Decision {
                    id: decision.id,
                    text: decision.text,
                },
            })
        })
        .collect()
}
