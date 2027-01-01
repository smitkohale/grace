//! Suggest an AI (spec §8.6).

use super::{ApiResult, Shared, blocking_api};
use crate::computer;
use crate::store::Store;
use crate::suggest::{self, Suggestions, Wanted};
use crate::timefmt::now_ms;
use axum::Json;
use axum::extract::State;
use serde::Deserialize;

/// Sent as a body, so what the person wants to do is in no address.
#[derive(Deserialize)]
pub(super) struct Asked {
    #[serde(default)]
    job: String,
    #[serde(default)]
    free: bool,
    #[serde(default)]
    local: bool,
}

pub(super) async fn suggest(
    State(state): State<Shared>,
    Json(asked): Json<Asked>,
) -> ApiResult<Suggestions> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let wanted = Wanted {
            job: &asked.job,
            free: asked.free,
            local: asked.local,
        };
        let suggestions = suggest::suggest(&store, &wanted, computer::this(), now_ms())?;
        Ok(Json(suggestions))
    })
    .await
}
