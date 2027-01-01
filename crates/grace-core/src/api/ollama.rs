//! The Ollama proxy (spec §8.7): the API behind its switch on Connections,
//! the question about a cloud model, and what a chat's page says was cut.

use super::rules::bad_input;
use super::{ApiError, ApiResult, Shared, blocking_api};
use crate::config::Config;
use crate::ollama_chats::{self, Request, Settings};
use crate::store::Store;
use crate::{ollama_switch, saved_chats};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

/// The settings, and how it's going.
#[derive(Debug, Serialize)]
pub(super) struct Now {
    #[serde(flatten)]
    settings: Settings,
    running: bool,
    /// Why it doesn't run though it's on.
    trouble: Option<String>,
    /// What an app uses in place of Ollama's own address.
    address: String,
    /// The cloud models that an app's request is held for.
    waiting: Vec<String>,
}

/// Hold `settle` for this.
fn now(state: &Shared) -> Result<Now, ApiError> {
    let settings = Config::load(&state.opts.grace_home)?.ollama_proxy;
    // Also tries again when it couldn't start; what's wrong is in `trouble`.
    let _ = state.ollama.follow(&settings);
    let (running, trouble) = state.ollama.now();
    Ok(Now {
        settings,
        running,
        trouble,
        address: format!("http://{}", state.ollama.address()),
        waiting: state.ollama.waiting(),
    })
}

pub(super) async fn get(State(state): State<Shared>) -> ApiResult<Now> {
    blocking_api(move || {
        let _settling = state.ollama.settle();
        now(&state).map(Json)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct Change {
    on: Option<bool>,
    pages: Option<Vec<String>>,
}

/// Switches it on or off, or changes the pages that may use it. One that
/// can't start stays off.
pub(super) async fn put(State(state): State<Shared>, Json(change): Json<Change>) -> ApiResult<Now> {
    blocking_api(move || {
        let _settling = state.ollama.settle();
        let home = &state.opts.grace_home;
        let mut config = Config::load(home)?;
        let before = config.ollama_proxy.clone();
        if let Some(pages) = change.pages {
            let pages = pages.iter().map(|page| ollama_switch::page(page));
            config.ollama_proxy.pages = pages.collect::<anyhow::Result<_>>().map_err(bad_input)?;
        }
        config.ollama_proxy.on = change.on.unwrap_or(before.on);
        if let Err(err) = state.ollama.follow(&config.ollama_proxy) {
            let _ = state.ollama.follow(&before);
            return Err(ApiError::Conflict(err.to_string()));
        }
        config.save(home)?;
        now(&state).map(Json)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct Answer {
    model: String,
    /// `null` takes an earlier answer back.
    allow: Option<bool>,
}

/// What the person says about a model that runs on other computers.
pub(super) async fn answer(
    State(state): State<Shared>,
    Json(answer): Json<Answer>,
) -> ApiResult<Now> {
    blocking_api(move || {
        if answer.model.trim().is_empty() {
            return Err(ApiError::BadRequest("Name the model.".into()));
        }
        let _settling = state.ollama.settle();
        ollama_chats::answer_about(&state.opts.grace_home, &answer.model, answer.allow)?;
        now(&state).map(Json)
    })
    .await
}

/// A chat's requests: how large each was, and which rules were cut.
pub(super) async fn requests(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<Vec<Request>> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        Ok(Json(ollama_chats::requests(&store, id)?))
    })
    .await
}

/// Deletes a chat that only Grace has: one with Ollama, or a saved web chat.
pub(super) async fn delete_chat(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    blocking_api(move || {
        let mut store = Store::open(&state.db_path())?;
        match saved_chats::delete(&mut store, &state.opts.grace_home, id)? {
            true => Ok(StatusCode::NO_CONTENT),
            false => Err(ApiError::NotFound),
        }
    })
    .await
}
