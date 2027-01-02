//! The Quick check (spec §8.8): what it would ask and cost, and asking after
//! a yes to exactly that.

use super::rules::{bad_input, project};
use super::{ApiError, ApiResult, Shared, blocking_api};
use crate::config::Config;
use crate::quick_ask::{self as quick, Chat, Done, Earlier, Offer, Ready, Stop, Wanted};
use crate::store::Store;
use crate::{ToolId, panics, timefmt};
use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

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

/// The latest check of each project since Grace started, by its folder. It
/// goes on when the page is left, and its answer waits here.
#[derive(Default)]
pub(super) struct Checks(Mutex<HashMap<String, Check>>);

struct Check {
    now: Now,
    stop: Stop,
}

/// How a project's latest check is going, or went.
#[derive(Debug, Clone, Serialize)]
pub(super) struct Now {
    ai: ToolId,
    /// `None` for a new chat.
    session: Option<Chat>,
    started_at: String,
    ended_at: Option<String>,
    #[serde(flatten)]
    state: How,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum How {
    Asking { stopping: bool },
    Done { result: Done },
    Stopped,
    Failed { why: String },
}

impl Checks {
    fn all(&self) -> MutexGuard<'_, HashMap<String, Check>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self, project: &str) -> Option<Now> {
        self.all().get(project).map(|check| check.now.clone())
    }

    fn end(&self, project: &str, state: How) {
        if let Some(check) = self.all().get_mut(project) {
            check.now.ended_at = Some(timefmt::now_rfc3339());
            check.now.state = state;
        }
    }
}

/// Starts asking, and answers at once. While one runs, pressing again gives
/// that one.
pub(super) async fn ask(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(agreed): Json<Agreed>,
) -> ApiResult<Now> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let project = project(&store, id)?;
        let env = &state.opts.discovery;
        let ready = quick::prepare(&store, env, &project, agreed.wanted).map_err(bad_input)?;
        if ready.token != agreed.token {
            return Err(ApiError::Conflict(quick::CHANGED.into()));
        }
        let now = {
            let mut checks = state.checks.all();
            if let Some(check) = checks.get(&project.path)
                && check.now.ended_at.is_none()
            {
                return Ok(Json(check.now.clone()));
            }
            let now = Now {
                ai: ready.plan.ai,
                session: ready.session.clone(),
                started_at: timefmt::now_rfc3339(),
                ended_at: None,
                state: How::Asking { stopping: false },
            };
            let stop = ready.stop();
            let check = Check {
                now: now.clone(),
                stop,
            };
            checks.insert(project.path.clone(), check);
            now
        };
        let shared = state.clone();
        std::thread::spawn(move || {
            let asked = panics::caught(|| quick::ask(&store, &project, &ready, &agreed.token));
            let ended = match asked {
                Ok(result) => How::Done { result },
                Err(_) if ready.stop().stopped() => How::Stopped,
                Err(err) => How::Failed {
                    why: format!("{err:#}"),
                },
            };
            shared.checks.end(&project.path, ended);
        });
        Ok(Json(now))
    })
    .await
}

/// How the latest check is going, and whether now is a good moment for one.
#[derive(Debug, Serialize)]
pub(super) struct Going {
    /// `None` when there was none since Grace started.
    now: Option<Now>,
    offer: Option<Offer>,
}

pub(super) async fn now(State(state): State<Shared>, Path(id): Path<i64>) -> ApiResult<Going> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let project = project(&store, id)?;
        let config = Config::load(&state.opts.grace_home)?;
        Ok(Json(Going {
            now: state.checks.now(&project.path),
            offer: quick::offer(&store, &config, &project)?,
        }))
    })
    .await
}

/// Stops the AI. It can take a few seconds, and it may have answered already.
pub(super) async fn stop(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<Option<Now>> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let project = project(&store, id)?;
        if let Some(check) = state.checks.all().get_mut(&project.path)
            && let How::Asking { stopping } = &mut check.now.state
        {
            *stopping = true;
            check.stop.stop();
        }
        Ok(Json(state.checks.now(&project.path)))
    })
    .await
}
