//! Where you left off (M3): Home's cards, a project's Overview, its tasks,
//! its uncommitted changes and its brief for new sessions.

use super::rules::{SwitchQuery, SwitchRequest, bad_input};
use super::{ApiError, ApiResult, Shared, blocking_api};
use crate::briefs;
use crate::claude_settings;
use crate::fixes::{AppliedSwitch, SwitchPlan};
use crate::overview::{self, Overview};
use crate::resume::{self, Home, Uncommitted};
use crate::store::Store;
use crate::tasks::{self, TaskList, UserTask};
use crate::timefmt;
use axum::Json;
use axum::extract::{Path, Query, State};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::path::Path as FsPath;

#[derive(Debug, Deserialize)]
pub(super) struct HomeParams {
    /// When "today" began on the person's clock, in ms since 1970.
    today_from: Option<String>,
}

pub(super) async fn home(
    State(state): State<Shared>,
    Query(params): Query<HomeParams>,
) -> ApiResult<Home> {
    let db = state.db_path();
    blocking_api(move || {
        let now = timefmt::now_ms();
        let today_from = match params.today_from {
            None => now - now.rem_euclid(24 * 60 * 60 * 1000),
            Some(text) => text.parse().map_err(|_| {
                ApiError::BadRequest("today_from is a time in milliseconds.".into())
            })?,
        };
        let store = Store::open(&db)?;
        Ok(Json(resume::home(&store, now, today_from)?))
    })
    .await
}

pub(super) async fn overview(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<Overview> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        let view = overview::overview(&store, id, timefmt::now_ms())?;
        Ok(Json(view.ok_or(ApiError::NotFound)?))
    })
    .await
}

/// The project's folder, or 404.
fn folder(store: &Store, id: i64) -> Result<String, ApiError> {
    Ok(store.project(id)?.ok_or(ApiError::NotFound)?.path)
}

pub(super) async fn list_tasks(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<TaskList> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        let folder = folder(&store, id)?;
        Ok(Json(tasks::list(&store, &folder)?))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct NewTask {
    text: String,
}

pub(super) async fn add_task(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(body): Json<NewTask>,
) -> ApiResult<UserTask> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        let folder = folder(&store, id)?;
        if body.text.trim().is_empty() {
            return Err(ApiError::BadRequest("Write the task first.".into()));
        }
        Ok(Json(tasks::add(&store, &folder, &body.text)?))
    })
    .await
}

/// The project's task, or 404.
fn own_task(store: &Store, id: i64, task: i64, deleted: bool) -> Result<(), ApiError> {
    let folder = folder(store, id)?;
    let path: Option<String> = store
        .conn()
        .query_row(
            "SELECT project_path FROM user_tasks
             WHERE id = ?1 AND (deleted_at IS NULL) = ?2",
            rusqlite::params![task, !deleted],
            |row| row.get(0),
        )
        .optional()?;
    match path {
        Some(path) if path == folder => Ok(()),
        _ => Err(ApiError::NotFound),
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct TaskChange {
    done: bool,
}

pub(super) async fn update_task(
    State(state): State<Shared>,
    Path((id, task)): Path<(i64, i64)>,
    Json(body): Json<TaskChange>,
) -> ApiResult<UserTask> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        own_task(&store, id, task, false)?;
        let changed = tasks::set_done(&store, task, body.done)?;
        Ok(Json(changed.ok_or(ApiError::NotFound)?))
    })
    .await
}

pub(super) async fn delete_task(
    State(state): State<Shared>,
    Path((id, task)): Path<(i64, i64)>,
) -> ApiResult<UserTask> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        own_task(&store, id, task, false)?;
        Ok(Json(
            tasks::delete(&store, task)?.ok_or(ApiError::NotFound)?,
        ))
    })
    .await
}

/// Undo for a deleted task.
pub(super) async fn restore_task(
    State(state): State<Shared>,
    Path((id, task)): Path<(i64, i64)>,
) -> ApiResult<UserTask> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        own_task(&store, id, task, true)?;
        Ok(Json(
            tasks::restore(&store, task)?.ok_or(ApiError::NotFound)?,
        ))
    })
    .await
}

/// The project folder's uncommitted changes; `null` when it isn't a git
/// repository on this computer.
pub(super) async fn uncommitted(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<Option<Uncommitted>> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        let folder = folder(&store, id)?;
        Ok(Json(resume::uncommitted(FsPath::new(&folder))))
    })
    .await
}

#[derive(Debug, Serialize)]
pub(super) struct Brief {
    /// Whether new Claude Code sessions in the project get it.
    on: bool,
    /// What a session starting now would get; `null` before the project's
    /// first session.
    text: Option<String>,
}

pub(super) async fn brief(State(state): State<Shared>, Path(id): Path<i64>) -> ApiResult<Brief> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        let folder = folder(&store, id)?;
        Ok(Json(Brief {
            on: briefs::is_on(FsPath::new(&folder)),
            text: briefs::text(&store, id, timefmt::now_ms())?,
        }))
    })
    .await
}

/// What turning a project's brief on or off would change, before anything is
/// written.
pub(super) async fn brief_preview(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Query(query): Query<SwitchQuery>,
) -> ApiResult<SwitchPlan> {
    let db = state.db_path();
    let grace_home = state.opts.grace_home.clone();
    let cli = state.opts.cli.clone();
    blocking_api(move || {
        let project = Store::open(&db)?.project(id)?.ok_or(ApiError::NotFound)?;
        briefs::plan(&grace_home, cli.as_deref(), &project, query.on)
            .map(Json)
            .map_err(bad_input)
    })
    .await
}

#[derive(Debug, Serialize)]
pub(super) struct AppliedBrief {
    #[serde(flatten)]
    switch: AppliedSwitch,
    /// Why a new session wouldn't get the brief, when Grace tried it after
    /// turning it on.
    problem: Option<String>,
}

/// Turns a project's brief on or off as one group of changes, undone
/// together, and tries it when it's on.
pub(super) async fn brief_apply(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(request): Json<SwitchRequest>,
) -> ApiResult<AppliedBrief> {
    let db = state.db_path();
    let grace_home = state.opts.grace_home.clone();
    let cli = state.opts.cli.clone();
    blocking_api(move || {
        let mut store = Store::open(&db)?;
        let project = store.project(id)?.ok_or(ApiError::NotFound)?;
        let switch = briefs::apply(
            &mut store,
            &grace_home,
            cli.as_deref(),
            &project,
            request.on,
            &request.files,
            timefmt::now_ms(),
        )
        .map_err(bad_input)?;
        let tried = claude_settings::test_brief(FsPath::new(&project.path), &grace_home)?;
        Ok(Json(AppliedBrief {
            switch,
            problem: tried.and_then(Result::err),
        }))
    })
    .await
}
