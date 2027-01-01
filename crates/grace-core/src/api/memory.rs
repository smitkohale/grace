//! The Memory check (spec §8.8): what AIs wrote down that goes against the
//! project's rules, and taking it out.

use super::rules::{bad_input, project};
use super::{ApiError, ApiResult, Shared, blocking_api};
use crate::config::Config;
use crate::memory_check::{self as memory, Places, Removal, Removed};
use crate::memory_watch::{self as watch, Look};
use crate::store::Store;
use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use std::path::PathBuf;

/// What each of these needs: the store, the project's folder, and where the
/// memories are for the tools that are switched on.
fn here(state: &Shared, id: i64) -> Result<(Store, PathBuf, Places), ApiError> {
    let store = Store::open(&state.db_path())?;
    let folder = PathBuf::from(project(&store, id)?.path);
    let config = Config::load(&state.opts.grace_home)?;
    let places = watch::places(&state.opts.discovery, &config);
    Ok((store, folder, places))
}

pub(super) async fn look(State(state): State<Shared>, Path(id): Path<i64>) -> ApiResult<Look> {
    blocking_api(move || {
        let (store, folder, places) = here(&state, id)?;
        Ok(Json(watch::look(&store, &places, &folder)?))
    })
    .await
}

/// What taking an entry out would change. Writes nothing.
pub(super) async fn removal(
    State(state): State<Shared>,
    Path((id, key)): Path<(i64, String)>,
) -> ApiResult<Removal> {
    blocking_api(move || {
        let (_, folder, places) = here(&state, id)?;
        let plan = memory::plan_removal(&places, &folder, &key);
        plan.map(Json).map_err(bad_input)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct Agreed {
    /// The plan's, as the person saw it.
    token: String,
}

pub(super) async fn remove(
    State(state): State<Shared>,
    Path((id, key)): Path<(i64, String)>,
    Json(agreed): Json<Agreed>,
) -> ApiResult<Removed> {
    blocking_api(move || {
        let (mut store, folder, places) = here(&state, id)?;
        let plan = memory::plan_removal(&places, &folder, &key).map_err(bad_input)?;
        if plan.token != agreed.token {
            return Err(ApiError::Conflict(memory::CHANGED.into()));
        }
        let home = &state.opts.grace_home;
        let removed = watch::take_out(&mut store, home, &places, &folder, &key, &agreed.token);
        removed.map(Json).map_err(ApiError::Internal)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct Dismissed {
    rule_id: String,
    dismissed: bool,
}

/// "It's fine", or not after all. Answers with the findings as they are then.
pub(super) async fn dismiss(
    State(state): State<Shared>,
    Path((id, key)): Path<(i64, String)>,
    Json(wanted): Json<Dismissed>,
) -> ApiResult<Look> {
    blocking_api(move || {
        let (store, folder, places) = here(&state, id)?;
        if !watch::dismiss(&store, &folder, &key, &wanted.rule_id, wanted.dismissed)? {
            return Err(ApiError::NotFound);
        }
        Ok(Json(watch::look(&store, &places, &folder)?))
    })
    .await
}
