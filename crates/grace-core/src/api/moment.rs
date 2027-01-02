//! Find the moment (spec §8.9): what a search would send and cost, one after
//! a yes to exactly that, how far it is, and stopping it.

use super::beside::Looking;
use super::rules::bad_input;
use super::{ApiError, ApiResult, Beside, Shared, blocking_api};
use crate::bisect::{Moment, Outcome, Stop};
use crate::config::Config;
use crate::moment::{self, Last, Progress, Ready, Shown, Wanted, Watch};
use crate::ollama_chats::{Notice, Tell};
use crate::pages;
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
        .route("/api/moments/running", get(running))
        .route("/api/incidents/{id}/moment", get(look).post(start))
        .route("/api/incidents/{id}/moment/plan", post(plan))
        .route("/api/incidents/{id}/moment/requests/{number}", get(request))
        .route("/api/incidents/{id}/moment/stop", post(stop))
}

/// The searches that run, and why one couldn't end, by problem.
pub(super) struct Searches {
    all: Mutex<HashMap<i64, One>>,
    /// What the tray says meanwhile.
    looking: Looking,
    /// How the person hears that one ended.
    ended: Tell,
}

enum One {
    Running {
        watch: Arc<Watch>,
        rule_id: String,
        most_answers: u32,
        cap: u64,
    },
    Failed(String),
}

impl One {
    fn running(&self) -> Option<Running> {
        let One::Running {
            watch,
            most_answers,
            cap,
            ..
        } = self
        else {
            return None;
        };
        Some(Running {
            progress: watch.progress(),
            most_answers: *most_answers,
            cap: *cap,
        })
    }
}

impl Searches {
    pub(super) fn new(beside: &Beside) -> Searches {
        Searches {
            all: Mutex::default(),
            looking: beside.looking.clone(),
            ended: beside.ended.clone(),
        }
    }

    /// Says in the tray how far the searches are.
    fn show(&self) {
        // Held while it's said, so that an older line can't come last.
        let all = self.all();
        let running: Vec<Running> = all.values().filter_map(One::running).collect();
        (self.looking)(match running.as_slice() {
            [] => None,
            [one] => Some(format!(
                "Looking for the moment: {} of at most {}",
                one.progress.answers, one.most_answers
            )),
            many => Some(format!("Looking for {} moments", many.len())),
        });
    }

    fn all(&self) -> MutexGuard<'_, HashMap<i64, One>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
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
    let (running, problem) = match state.searches.all().get(&id) {
        Some(One::Failed(why)) => (None, Some(why.clone())),
        Some(one) => (one.running(), None),
        None => (None, None),
    };
    Ok(Now {
        running,
        last: moment::last(&Store::open(&state.db_path())?, id)?,
        problem,
    })
}

#[derive(Serialize)]
struct Elsewhere {
    incident_id: i64,
    rule_id: String,
    #[serde(flatten)]
    running: Running,
}

/// Every search that runs now.
async fn running(State(state): State<Shared>) -> Json<Vec<Elsewhere>> {
    let all = state.searches.all();
    let mut found: Vec<Elsewhere> = all
        .iter()
        .filter_map(|(id, one)| match one {
            One::Running { rule_id, .. } => Some(Elsewhere {
                incident_id: *id,
                rule_id: rule_id.clone(),
                running: one.running()?,
            }),
            One::Failed(_) => None,
        })
        .collect();
    found.sort_by_key(|one| one.incident_id);
    Json(found)
}

/// What a notification says when a search ended. `None` when the person ended
/// it.
fn notice(problem: i64, rule: &str, searched: &anyhow::Result<Moment>) -> Option<Notice> {
    let (title, said) = match searched {
        Ok(found) => match &found.outcome {
            Outcome::Stopped {
                why: Stop::StoppedByYou,
                ..
            } => return None,
            Outcome::Found { .. } => (format!("I found the moment for {rule}"), &found.sentence),
            _ => (
                format!("I looked for the moment for {rule}"),
                &found.sentence,
            ),
        },
        Err(err) => (
            format!("I couldn't look for the moment for {rule}"),
            &format!("{err:#}"),
        ),
    };
    Some(Notice {
        title,
        body: format!("{said} Open Grace to see more."),
        page: pages::moment(problem),
        cloud_model: None,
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
        let theirs = Arc::downgrade(&state);
        let watch = Arc::new(Watch::telling(move || {
            if let Some(state) = theirs.upgrade() {
                state.searches.show();
            }
        }));
        {
            let mut all = state.searches.all();
            if let Some(One::Running { .. }) = all.get(&id) {
                return Err(ApiError::Conflict("Grace is already looking.".into()));
            }
            let one = One::Running {
                watch: watch.clone(),
                rule_id: ready.rule_id.clone(),
                most_answers: ready.estimate.runs,
                cap: ready.cap,
            };
            all.insert(id, one);
        }
        state.searches.show();
        let started = now(&state, id);
        std::thread::spawn(move || {
            let searched = panics::caught(|| {
                let store = Store::open(&state.db_path())?;
                moment::search(&store, state.opts.keys, &ready, &agreed.token, &watch)
            });
            let notice = notice(id, &ready.rule_id, &searched);
            {
                let mut all = state.searches.all();
                match searched {
                    Ok(_) => all.remove(&id),
                    Err(err) => all.insert(id, One::Failed(format!("{err:#}"))),
                };
            }
            state.searches.show();
            if let Some(notice) = notice {
                (state.searches.ended)(notice);
            }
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
