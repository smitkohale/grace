//! Context packs and the profile in them (spec §8.7): the API behind
//! "Continue in ChatGPT, Claude or Gemini".

use super::rules::{bad_input, project};
use super::{ApiResult, Shared, blocking_api};
use crate::pack::{self, Pack, Target};
use crate::profile::{self, Profile};
use crate::store::Store;
use crate::timefmt::now_ms;
use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
pub(super) struct Wanted {
    #[serde(rename = "for")]
    target: Target,
    budget: Option<usize>,
}

pub(super) async fn pack(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Query(wanted): Query<Wanted>,
) -> ApiResult<Pack> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let project = project(&store, id)?;
        let pack = pack::for_project(&store, &project, wanted.target, wanted.budget, now_ms());
        pack.map(Json).map_err(bad_input)
    })
    .await
}

pub(super) async fn profile(State(state): State<Shared>) -> ApiResult<Option<Profile>> {
    blocking_api(move || Ok(Json(profile::get(&Store::open(&state.db_path())?)?))).await
}

#[derive(Debug, Deserialize)]
pub(super) struct Approved {
    text: String,
}

/// The profile as it is now, and as it was, so that it can be put back.
#[derive(Debug, Serialize)]
pub(super) struct Saved {
    profile: Option<Profile>,
    before: Option<Profile>,
}

pub(super) async fn save_profile(
    State(state): State<Shared>,
    Json(approved): Json<Approved>,
) -> ApiResult<Saved> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let before = profile::get(&store)?;
        let profile = profile::set(&store, &approved.text).map_err(bad_input)?;
        Ok(Json(Saved { profile, before }))
    })
    .await
}
