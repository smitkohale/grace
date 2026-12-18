//! A project's Overview (spec §8.4): the last [`OVERVIEW_DAYS`] as a
//! timeline of sessions, context changes, problems, decisions and your
//! tasks, newest first. Each item points at where it came from.

use crate::incidents;
use crate::keep::Keep;
use crate::resume::ProjectRef;
use crate::store::{SessionQuery, Store};
use crate::{BoundaryKind, timefmt};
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
    /// `session`, `context_change`, `problem`, `decision`, `task_added` or
    /// `task_done`.
    pub kind: String,
    pub at: String,
    pub text: String,
    pub session_ref: Option<i64>,
    pub line_no: Option<u64>,
    pub incident_id: Option<i64>,
    pub task_id: Option<i64>,
}

impl TimelineItem {
    fn new(kind: &str, at: String, text: String) -> Self {
        TimelineItem {
            kind: kind.into(),
            at,
            text,
            session_ref: None,
            line_no: None,
            incident_id: None,
            task_id: None,
        }
    }
}

/// The project's last [`OVERVIEW_DAYS`] up to `now_ms`; `None` when there's
/// no such project.
pub fn overview(store: &Store, project_id: i64, now_ms: i64) -> Result<Option<Overview>> {
    let Some(project) = store.project(project_id)? else {
        return Ok(None);
    };
    let from = timefmt::format_rfc3339_ms(now_ms - OVERVIEW_DAYS * DAY_MS);
    let mut items = Vec::new();

    let sessions = store.list_sessions(&SessionQuery {
        project: Some(project.path.clone()),
        limit: 10_000,
        ..SessionQuery::default()
    })?;
    for session in sessions {
        if session
            .last_active_at
            .as_deref()
            .is_none_or(|at| at < from.as_str())
        {
            continue;
        }
        let Some(at) = session
            .started_at
            .clone()
            .or(session.last_active_at.clone())
        else {
            continue;
        };
        let text = session
            .title
            .clone()
            .or(session.last_prompt.clone())
            .unwrap_or_else(|| format!("{} session", session.tool.display_name()));
        let mut item = TimelineItem::new("session", at, text);
        item.session_ref = Some(session.id);
        items.push(item);
    }

    let mut statement = store.conn().prepare_cached(
        "SELECT b.session_ref, b.kind, b.line_no, b.ts
         FROM boundaries b JOIN sessions s ON s.id = b.session_ref
         WHERE s.project_id = ?1 AND b.ts >= ?2 AND b.kind != 'session_start'",
    )?;
    let rows = statement.query_map(params![project.id, from], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    for row in rows {
        let (session_ref, kind, line_no, at) = row?;
        let text = match BoundaryKind::parse(&kind) {
            Some(BoundaryKind::Compaction) => "Context compacted",
            Some(BoundaryKind::Resume) => "Session resumed",
            Some(BoundaryKind::ModelSwitch) => "Model switched",
            Some(BoundaryKind::Handoff) => "Handed off",
            _ => "Context changed",
        };
        let mut item = TimelineItem::new("context_change", at, text.into());
        item.session_ref = Some(session_ref);
        item.line_no = Some(line_no as u64);
        items.push(item);
    }

    for incident in incidents::list(store, Some(&project.path))? {
        if incident.opened_at.as_str() < from.as_str() {
            continue;
        }
        let text = format!("{} {}", incident.rule_id, incident.rule_text);
        let mut item = TimelineItem::new("problem", incident.opened_at.clone(), text);
        item.incident_id = Some(incident.id);
        items.push(item);
    }

    // A project whose keep file can't be read just shows no decisions.
    if let Ok(Some(keep)) = Keep::load(Path::new(&project.path))
        && let Ok(decisions) = keep.decisions()
    {
        let from_day = &from[..10];
        for decision in decisions {
            let Some(date) = decision.date.filter(|date| date.len() >= 10) else {
                continue;
            };
            if &date[..10] < from_day {
                continue;
            }
            let at = format!("{}T00:00:00.000Z", &date[..10]);
            let text = format!("{} {}", decision.id, decision.text);
            items.push(TimelineItem::new("decision", at, text));
        }
    }

    let mut statement = store.conn().prepare_cached(
        "SELECT id, text, created_at, done_at FROM user_tasks
         WHERE project_path = ?1 AND deleted_at IS NULL",
    )?;
    let rows = statement.query_map([&project.path], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    for row in rows {
        let (id, text, created_at, done_at) = row?;
        let events = [("task_added", Some(created_at)), ("task_done", done_at)];
        for (kind, at) in events {
            if let Some(at) = at.filter(|at| at.as_str() >= from.as_str()) {
                let mut item = TimelineItem::new(kind, at, text.clone());
                item.task_id = Some(id);
                items.push(item);
            }
        }
    }

    let when = |item: &TimelineItem| timefmt::parse_rfc3339_ms(&item.at).unwrap_or(0);
    items.sort_by_key(|item| std::cmp::Reverse(when(item)));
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
