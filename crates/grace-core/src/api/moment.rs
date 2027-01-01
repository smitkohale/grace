//! Find the moment (spec §8.9): what a search would send and cost, one after
//! a yes to exactly that, how far it is, and stopping it.

use super::rules::bad_input;
use super::{ApiError, ApiResult, Shared, blocking_api};
use crate::config::Config;
use crate::moment::{self, Last, Progress, Ready, Shown, Wanted, Watch};
use crate::panics;
use crate::store::Store;
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/incidents/{id}/moment", get(look).post(start))
        .route("/api/incidents/{id}/moment/plan", post(plan))
        .route("/api/incidents/{id}/moment/requests/{number}", get(request))
        .route("/api/incidents/{id}/moment/stop", post(stop))
}

/// The searches that run, and why one couldn't end, by problem.
#[derive(Default)]
pub(super) struct Searches(Mutex<HashMap<i64, One>>);

enum One {
    Running {
        watch: Arc<Watch>,
        most_answers: u32,
        cap: u64,
    },
    Failed(String),
}

impl Searches {
    fn all(&self) -> MutexGuard<'_, HashMap<i64, One>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Serialize)]
struct Running {
    #[serde(flatten)]
    progress: Progress,
    /// The most answers it asks for.
    most_answers: u32,
    cap: u64,
}

/// Where looking for a problem's moment stands.
#[derive(Serialize)]
struct Now {
    running: Option<Running>,
    /// What the last search found.
    last: Option<Last>,
    /// Why the last one ended without an answer, when that's on Grace.
    problem: Option<String>,
}

fn now(state: &Shared, id: i64) -> Result<Now, ApiError> {
    let (mut running, mut problem) = (None, None);
    match state.searches.all().get(&id) {
        Some(One::Running {
            watch,
            most_answers,
            cap,
        }) => {
            running = Some(Running {
                progress: watch.progress(),
                most_answers: *most_answers,
                cap: *cap,
            });
        }
        Some(One::Failed(why)) => problem = Some(why.clone()),
        None => {}
    }
    Ok(Now {
        running,
        last: moment::last(&Store::open(&state.db_path())?, id)?,
        problem,
    })
}

async fn look(State(state): State<Shared>, Path(id): Path<i64>) -> ApiResult<Now> {
    blocking_api(move || now(&state, id).map(Json)).await
}

fn prepared(state: &Shared, id: i64, wanted: Wanted) -> Result<(Store, Ready), ApiError> {
    let store = Store::open(&state.db_path())?;
    if crate::incidents::detail(&store, id)?.is_none() {
        return Err(ApiError::NotFound);
    }
    let config = Config::load(&state.opts.grace_home)?;
    let ready = moment::prepare(&store, &config, id, wanted).map_err(bad_input)?;
    Ok((store, ready))
}

async fn plan(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(wanted): Json<Wanted>,
) -> ApiResult<Ready> {
    blocking_api(move || Ok(Json(prepared(&state, id, wanted)?.1))).await
}

/// One of the requests in full, for "Show exactly what I'd send".
async fn request(
    State(state): State<Shared>,
    Path((id, number)): Path<(i64, usize)>,
    Query(wanted): Query<Wanted>,
) -> ApiResult<Shown> {
    blocking_api(move || {
        let (_, ready) = prepared(&state, id, wanted)?;
        ready.shown(number).map(Json).map_err(bad_input)
    })
    .await
}

#[derive(Debug, Deserialize)]
struct Agreed {
    /// The same as for the plan.
    #[serde(flatten)]
    wanted: Wanted,
    /// The plan's, as the person saw it.
    token: String,
}

/// Starts a search in the background. Leaving the page doesn't stop it.
async fn start(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(agreed): Json<Agreed>,
) -> ApiResult<Now> {
    blocking_api(move || {
        let (_, ready) = prepared(&state, id, agreed.wanted)?;
        if let Some(needs) = ready.needs {
            return Err(ApiError::BadRequest(needs));
        }
        if ready.token.as_ref() != Some(&agreed.token) {
            return Err(ApiError::Conflict(moment::CHANGED.into()));
        }
        let watch = Arc::new(Watch::default());
        {
            let mut all = state.searches.all();
            if let Some(One::Running { .. }) = all.get(&id) {
                return Err(ApiError::Conflict("Grace is already looking.".into()));
            }
            let one = One::Running {
                watch: watch.clone(),
                most_answers: ready.estimate.runs,
                cap: ready.cap,
            };
            all.insert(id, one);
        }
        let started = now(&state, id);
        std::thread::spawn(move || {
            let searched = panics::caught(|| {
                let store = Store::open(&state.db_path())?;
                moment::search(&store, state.opts.keys, &ready, &agreed.token, &watch)
            });
            let mut all = state.searches.all();
            match searched {
                Ok(_) => all.remove(&id),
                Err(err) => all.insert(id, One::Failed(format!("{err:#}"))),
            };
        });
        started.map(Json)
    })
    .await
}

/// Stops a search at the next piece of an answer. What was paid for is kept.
async fn stop(State(state): State<Shared>, Path(id): Path<i64>) -> ApiResult<Now> {
    blocking_api(move || {
        if let Some(One::Running { watch, .. }) = state.searches.all().get(&id) {
            watch.stop();
        }
        now(&state, id).map(Json)
    })
    .await
}
