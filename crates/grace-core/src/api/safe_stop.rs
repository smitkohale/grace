//! Safe stop (M7): its switch, a project's checkpoints, what going back to
//! one would change, and going back after the person's yes.

use super::rules::{SwitchQuery, SwitchRequest, bad_input};
use super::{ApiError, ApiResult, AppState, Shared, blocking_api};
use crate::checkpoints::{self, Checkpoint, Preview, Reason, Stop};
use crate::fixes::SwitchPlan;
use crate::resume::{Home, NeedsALook};
use crate::safe_stop::{self, Applied, State as SafeStop, WentBack};
use crate::store::{ProjectRow, Store};
use crate::{paths, resume, timefmt};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::path::Path as FsPath;

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/projects/{id}/safe-stop", get(state).post(switch))
        .route("/api/projects/{id}/safe-stop/preview", get(switch_preview))
        .route("/api/projects/{id}/safe-stop/dismiss", post(dismiss))
        .route("/api/projects/{id}/safe-stop/settle", post(settle))
        .route("/api/projects/{id}/checkpoints", post(make))
        .route("/api/projects/{id}/checkpoints/{at}", get(preview))
        .route("/api/projects/{id}/checkpoints/{at}/restore", post(restore))
}

/// What the person can do something about, as a page can tell it apart:
/// `{"error": "…", "stop": {"kind": "changed"}}`.
enum Refused {
    Stop(Stop),
    Api(ApiError),
}

impl<E: Into<anyhow::Error>> From<E> for Refused {
    fn from(err: E) -> Self {
        match err.into().downcast::<Stop>() {
            Ok(stop) => Refused::Stop(stop),
            Err(err) => Refused::Api(ApiError::Internal(err)),
        }
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let stop = match self {
            Refused::Api(err) => return err.into_response(),
            Refused::Stop(stop) => stop,
        };
        let status = match stop {
            Stop::Gone => StatusCode::NOT_FOUND,
            _ => StatusCode::CONFLICT,
        };
        let body = json!({ "error": stop.to_string(), "stop": stop });
        (status, Json(body)).into_response()
    }
}

/// Runs `work` for a project off the async threads.
async fn in_project<T: Send + 'static>(
    state: Shared,
    id: i64,
    work: impl FnOnce(&AppState, Store, ProjectRow) -> Result<T, Refused> + Send + 'static,
) -> Result<Json<T>, Refused> {
    let done = blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let project = store.project(id)?.ok_or(ApiError::NotFound)?;
        Ok(work(&state, store, project))
    });
    done.await.map_err(Refused::Api)?.map(Json)
}

/// Adds the AIs' requests to what needs a look on Home, first: an AI waits.
pub(super) fn add_requests(
    store: &Store,
    grace_home: &FsPath,
    home: &mut Home,
) -> anyhow::Result<()> {
    let waiting = safe_stop::waiting(grace_home)?;
    if waiting.is_empty() {
        return Ok(());
    }
    let projects = store.list_projects()?;
    for one in waiting.into_iter().rev() {
        let key = paths::folder_key(&one.project);
        let same = |row: &&ProjectRow| paths::folder_key(&row.path) == key;
        if let Some(row) = projects.iter().find(same) {
            let asked = NeedsALook::SafeStop {
                project_id: row.id,
                project: row.name.clone(),
                tool: one.asked.ai,
            };
            home.needs_a_look.insert(0, asked);
            home.all_reached_today = false;
        }
    }
    Ok(())
}

/// How things are when the project opens. Old checkpoints go first.
async fn state(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<Json<SafeStop>, Refused> {
    in_project(state, id, |state, _, project| {
        let folder = FsPath::new(&project.path);
        Ok(safe_stop::state(
            &state.hooks()?,
            folder,
            timefmt::now_ms(),
        )?)
    })
    .await
}

/// What turning it on or off would change, before anything is written.
async fn switch_preview(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Query(query): Query<SwitchQuery>,
) -> ApiResult<SwitchPlan> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let project = store.project(id)?.ok_or(ApiError::NotFound)?;
        safe_stop::plan(&state.hooks()?, &project, query.on)
            .map(Json)
            .map_err(bad_input)
    })
    .await
}

async fn switch(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(request): Json<SwitchRequest>,
) -> ApiResult<Applied> {
    blocking_api(move || {
        let mut store = Store::open(&state.db_path())?;
        let project = store.project(id)?.ok_or(ApiError::NotFound)?;
        safe_stop::apply(
            &mut store,
            &state.hooks()?,
            &project,
            request.on,
            &request.files,
            timefmt::now_ms(),
        )
        .map(Json)
        .map_err(bad_input)
    })
    .await
}

/// The person looked at what an AI asked for, and doesn't need it.
async fn dismiss(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<Json<SafeStop>, Refused> {
    in_project(state, id, |state, _, project| {
        let (folder, now) = (FsPath::new(&project.path), timefmt::now_ms());
        safe_stop::dismiss(&state.opts.grace_home, folder, now)?;
        Ok(safe_stop::state(&state.hooks()?, folder, now)?)
    })
    .await
}

/// The person is done with what was left of going back. What no checkpoint
/// has stays, so `cut_off` still names it.
async fn settle(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<Json<SafeStop>, Refused> {
    in_project(state, id, |state, _, project| {
        let (folder, now) = (FsPath::new(&project.path), timefmt::now_ms());
        checkpoints::settle(folder)?;
        Ok(safe_stop::state(&state.hooks()?, folder, now)?)
    })
    .await
}

/// A checkpoint because the person wants one now.
async fn make(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<Json<Checkpoint>, Refused> {
    in_project(state, id, |_, _, project| {
        let folder = FsPath::new(&project.path);
        let now = timefmt::now_ms();
        Ok(checkpoints::make(folder, Reason::Asked, now)?)
    })
    .await
}

/// What going back to a checkpoint would change. Changes nothing.
async fn preview(
    State(state): State<Shared>,
    Path((id, at)): Path<(i64, String)>,
) -> Result<Json<Preview>, Refused> {
    in_project(state, id, move |_, _, project| {
        Ok(checkpoints::preview(FsPath::new(&project.path), &at)?)
    })
    .await
}

#[derive(Debug, Deserialize)]
struct GoBack {
    /// `seen` of the preview that the person looked at.
    seen: String,
    /// The person's own yes to it.
    #[serde(default)]
    yes: bool,
}

async fn restore(
    State(state): State<Shared>,
    Path((id, at)): Path<(i64, String)>,
    Json(request): Json<GoBack>,
) -> Result<Json<WentBack>, Refused> {
    in_project(state, id, move |state, store, project| {
        let card = resume::card(&store, project.id).ok().flatten();
        Ok(safe_stop::go_back(
            &state.opts.grace_home,
            FsPath::new(&project.path),
            &at,
            &request.seen,
            request.yes,
            card.as_ref(),
            timefmt::now_ms(),
        )?)
    })
    .await
}
