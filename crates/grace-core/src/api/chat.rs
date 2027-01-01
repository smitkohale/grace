//! Ask Grace (spec §8.6): the drawer. An answer comes in the background, and
//! the drawer asks how far it is.

use super::rules::{bad_input, project};
use super::{ApiError, ApiResult, Shared, blocking_api};
use crate::chat::{self, Message, State as Is};
use crate::config::Config;
use crate::panics;
use crate::store::Store;
use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// An answer that's on its way.
#[derive(Default)]
pub(super) struct Coming {
    so_far: Mutex<String>,
    stop: AtomicBool,
}

#[derive(Default)]
pub(super) struct Answers(Mutex<HashMap<i64, Arc<Coming>>>);

impl Answers {
    fn all(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Arc<Coming>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The message with what has come of its answer.
    fn so_far(&self, mut message: Message) -> Message {
        if let (Is::Ready | Is::Sent, Some(coming)) = (message.state, self.all().get(&message.id)) {
            message.state = Is::Sent;
            let so_far = coming.so_far.lock().unwrap_or_else(PoisonError::into_inner);
            message.answer = Some(so_far.clone()).filter(|text| !text.is_empty());
        }
        message
    }
}

#[derive(Debug, Serialize)]
pub(super) struct Chat {
    /// Oldest first.
    messages: Vec<Message>,
}

pub(super) async fn list(State(state): State<Shared>) -> ApiResult<Chat> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let coming: Vec<i64> = state.answers.all().keys().copied().collect();
        chat::give_up_on_lost(&store, &coming)?;
        let messages = chat::messages(&store)?;
        let messages = messages.into_iter().map(|one| state.answers.so_far(one));
        Ok(Json(Chat {
            messages: messages.collect(),
        }))
    })
    .await
}

pub(super) async fn one(State(state): State<Shared>, Path(id): Path<i64>) -> ApiResult<Message> {
    blocking_api(move || {
        let message = chat::get(&Store::open(&state.db_path())?, id)?;
        let message = message.ok_or(ApiError::NotFound)?;
        Ok(Json(state.answers.so_far(message)))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct Asked {
    question: String,
    project_id: Option<i64>,
}

/// Looks for what fits. An AI on this computer starts at once; one elsewhere
/// waits until the person has seen what goes out.
pub(super) async fn ask(
    State(state): State<Shared>,
    Json(asked): Json<Asked>,
) -> ApiResult<Message> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let config = Config::load(&state.opts.grace_home)?;
        let about = asked.project_id.map(|id| project(&store, id)).transpose()?;
        let about = about.as_ref().map(|project| project.path.as_str());
        let home = &state.opts.discovery.home;
        let message =
            chat::ask(&store, &config, home, about, &asked.question).map_err(bad_input)?;
        let here = message
            .preview
            .as_ref()
            .is_some_and(|preview| !preview.cloud);
        match message.state == Is::Ready && here {
            true => start(&state, &store, message.id).map(Json),
            false => Ok(Json(message)),
        }
    })
    .await
}

pub(super) async fn send(State(state): State<Shared>, Path(id): Path<i64>) -> ApiResult<Message> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        start(&state, &store, id).map(Json)
    })
    .await
}

fn start(state: &Shared, store: &Store, id: i64) -> Result<Message, ApiError> {
    let mut message = chat::get(store, id)?.ok_or(ApiError::NotFound)?;
    if message.state != Is::Ready {
        return Err(ApiError::Conflict("It was sent already.".into()));
    }
    let coming = Arc::new(Coming::default());
    {
        let mut all = state.answers.all();
        if all.contains_key(&id) {
            return Err(ApiError::Conflict("It was sent already.".into()));
        }
        all.insert(id, coming.clone());
    }
    let state = state.clone();
    std::thread::spawn(move || {
        // What goes wrong with the AI is kept with the message.
        let sent = panics::caught(|| {
            let store = Store::open(&state.db_path())?;
            chat::send(&store, state.opts.keys, id, &mut |piece| {
                let mut so_far = coming.so_far.lock().unwrap_or_else(PoisonError::into_inner);
                so_far.push_str(piece);
                !coming.stop.load(Ordering::Relaxed)
            })
        });
        if let Err(err) = sent {
            let failed = Store::open(&state.db_path());
            let _ = failed.and_then(|store| chat::fail(&store, id, &format!("{err:#}")));
        }
        state.answers.all().remove(&id);
    });
    message.state = Is::Sent;
    Ok(message)
}

/// Stops an answer, or leaves a question unsent.
pub(super) async fn stop(State(state): State<Shared>, Path(id): Path<i64>) -> ApiResult<Message> {
    blocking_api(move || {
        let coming = state.answers.all().get(&id).cloned();
        let started = coming.is_some_and(|coming| {
            coming.stop.store(true, Ordering::Relaxed);
            let so_far = coming.so_far.lock().unwrap_or_else(PoisonError::into_inner);
            !so_far.trim().is_empty()
        });
        let store = Store::open(&state.db_path())?;
        // With words already there, the answer ends at the next one.
        let message = match started {
            true => chat::get(&store, id)?,
            false => chat::cancel(&store, id)?,
        };
        let message = message.ok_or(ApiError::NotFound)?;
        Ok(Json(state.answers.so_far(message)))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct SetChange {
    done: bool,
}

pub(super) async fn set_change(
    State(state): State<Shared>,
    Path((id, at)): Path<(i64, usize)>,
    Json(set): Json<SetChange>,
) -> ApiResult<Message> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let message = chat::set_change(&store, id, at, set.done).map_err(bad_input)?;
        message.map(Json).ok_or(ApiError::NotFound)
    })
    .await
}

pub(super) async fn clear(State(state): State<Shared>) -> ApiResult<Chat> {
    blocking_api(move || {
        for coming in state.answers.all().values() {
            coming.stop.store(true, Ordering::Relaxed);
        }
        chat::clear(&Store::open(&state.db_path())?)?;
        Ok(Json(Chat {
            messages: Vec::new(),
        }))
    })
    .await
}
