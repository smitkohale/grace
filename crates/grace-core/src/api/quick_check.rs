//! The Quick check (spec §8.8): what it would ask and cost, and asking after
//! a yes to exactly that.

use super::rules::{bad_input, project};
use super::{ApiError, ApiResult, Shared, blocking_api};
use crate::quick_ask::{self as quick, Done, Earlier, Ready, Wanted};
use crate::store::Store;
use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;

pub(super) async fn recent(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<Vec<Earlier>> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        Ok(Json(quick::recent(&store, &project(&store, id)?)?))
    })
    .await
}

pub(super) async fn plan(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(wanted): Json<Wanted>,
) -> ApiResult<Ready> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let project = project(&store, id)?;
        let ready = quick::prepare(&store, &state.opts.discovery, &project, wanted);
        ready.map(Json).map_err(bad_input)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct Agreed {
    /// The same as for the plan.
    #[serde(flatten)]
    wanted: Wanted,
    /// The plan's, as the person saw it.
    token: String,
}

/// Asks, and waits for the answer: up to a few minutes.
pub(super) async fn ask(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(agreed): Json<Agreed>,
) -> ApiResult<Done> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let project = project(&store, id)?;
        let env = &state.opts.discovery;
        let ready = quick::prepare(&store, env, &project, agreed.wanted).map_err(bad_input)?;
        if ready.token != agreed.token {
            return Err(ApiError::Conflict(quick::CHANGED.into()));
        }
        let done = quick::ask(&store, &project, &ready, &agreed.token);
        done.map(Json).map_err(ApiError::Internal)
    })
    .await
}
