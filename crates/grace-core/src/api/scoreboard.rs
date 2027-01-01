//! The Scoreboard (spec §8.10): how well each AI kept the rules. Read-only.

use super::{ApiError, ApiResult, Shared, blocking_api};
use crate::scoreboard::{self, DAYS, Scope, Scoreboard};
use crate::store::Store;
use crate::timefmt::now_ms;
use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(super) struct Params {
    /// How far back to look.
    days: Option<i64>,
    /// Only this project's sessions.
    project: Option<i64>,
}

pub(super) async fn scoreboard(
    State(state): State<Shared>,
    Query(params): Query<Params>,
) -> ApiResult<Scoreboard> {
    let db = state.db_path();
    blocking_api(move || {
        let days = params.days.unwrap_or(DAYS);
        if !(1..=3650).contains(&days) {
            let message = "days is a number from 1 to 3650.";
            return Err(ApiError::BadRequest(message.into()));
        }
        let store = Store::open(&db)?;
        let project = match params.project {
            Some(id) => Some(store.project(id)?.ok_or(ApiError::NotFound)?.path),
            None => None,
        };
        let scope = Scope { days, project };
        Ok(Json(scoreboard::scoreboard(&store, &scope, now_ms())?))
    })
    .await
}
