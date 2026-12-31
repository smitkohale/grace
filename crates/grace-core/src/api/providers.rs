//! The AIs behind Ask Grace (spec §8.6), on Connections. A key comes in
//! here once, on its way to the keychain, and never goes out again.

use super::rules::bad_input;
use super::{ApiError, ApiResult, Shared, blocking_api};
use crate::config::Config;
use crate::keys::Key;
use crate::providers::{self, Kind, Model, OLLAMA, OTHER, PRESETS, Preset, Provider};
use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize)]
pub(super) struct Ais {
    /// The one that answers. `None` is "No AI".
    chosen: Option<String>,
    set_up: Vec<SetUp>,
    presets: &'static [Preset],
    /// What Ollama has, when it's running.
    ollama: Option<Vec<Model>>,
}

#[derive(Debug, Serialize)]
struct SetUp {
    #[serde(flatten)]
    provider: Provider,
    name: String,
}

fn ais(state: &Shared) -> Result<Ais, ApiError> {
    let config = Config::load(&state.opts.grace_home)?;
    let chosen = config.provider().map(|provider| provider.id.clone());
    let ollama = Provider::ollama(state.opts.discovery.ollama_addr, "");
    let set_up = config.providers.into_values().map(|provider| SetUp {
        name: provider.name(),
        provider,
    });
    Ok(Ais {
        chosen,
        set_up: set_up.collect(),
        presets: PRESETS,
        ollama: providers::models(&ollama, None).ok(),
    })
}

pub(super) async fn list(State(state): State<Shared>) -> ApiResult<Ais> {
    blocking_api(move || ais(&state).map(Json)).await
}

/// What the person filled in. Without a key, the saved one counts.
#[derive(Deserialize)]
pub(super) struct Filled {
    address: Option<String>,
    key: Option<String>,
    #[serde(default)]
    model: String,
}

impl Filled {
    fn provider(&self, state: &Shared, id: &str) -> Result<Provider, ApiError> {
        let model = self.model.trim();
        if id == OLLAMA {
            return Ok(Provider::ollama(state.opts.discovery.ollama_addr, model));
        }
        if let Some(preset) = providers::preset(id) {
            return Ok(Provider::from_preset(preset, model));
        }
        if id != OTHER {
            return Err(ApiError::NotFound);
        }
        let address = self.address.as_deref().unwrap_or_default();
        Ok(Provider {
            id: OTHER.into(),
            kind: Kind::OpenAi,
            address: providers::checked_address(address).map_err(bad_input)?,
            model: model.into(),
            keyless: false,
        })
    }

    /// Whether the keychain may have a key for it. Only asked then: on some
    /// computers there's no keychain, and an AI may need no key.
    fn has_saved(&self, state: &Shared, provider: &Provider) -> Result<bool, ApiError> {
        let config = Config::load(&state.opts.grace_home)?;
        let saved = config.providers.get(&provider.id);
        Ok(saved.is_some_and(|saved| !saved.keyless && saved.address == provider.address))
    }

    fn key(&self, state: &Shared, provider: &Provider) -> Result<Option<Key>, ApiError> {
        if provider.kind == Kind::Ollama {
            return Ok(None);
        }
        let typed = self.key.as_deref().filter(|key| !key.trim().is_empty());
        let key = match typed {
            Some(typed) => Some(Key::new(typed)),
            None if !self.has_saved(state, provider)? => None,
            None => (state.opts.keys)
                .get(&provider.id, &provider.address)
                .transpose(),
        };
        let key = key.transpose().map_err(bad_input)?;
        if key.is_none() && provider.id != OTHER {
            return Err(ApiError::BadRequest("Paste the key first.".into()));
        }
        Ok(key)
    }
}

/// Tries the address and key, and returns the models to pick from. Saves
/// nothing.
pub(super) async fn models(
    State(state): State<Shared>,
    Path(id): Path<String>,
    Json(filled): Json<Filled>,
) -> ApiResult<Vec<Model>> {
    blocking_api(move || {
        let provider = filled.provider(&state, &id)?;
        let key = filled.key(&state, &provider)?;
        let models = providers::models(&provider, key.as_ref())
            .map_err(|trouble| ApiError::BadRequest(trouble.sentence(&provider)))?;
        Ok(Json(models))
    })
    .await
}

/// Saves an AI, its key in the keychain, and lets it answer from now on.
pub(super) async fn save(
    State(state): State<Shared>,
    Path(id): Path<String>,
    Json(filled): Json<Filled>,
) -> ApiResult<Ais> {
    blocking_api(move || {
        let mut provider = filled.provider(&state, &id)?;
        if provider.model.is_empty() {
            return Err(ApiError::BadRequest("Pick a model first.".into()));
        }
        let key = filled.key(&state, &provider)?;
        if let (Some(typed), Some(_)) = (&filled.key, &key)
            && !typed.trim().is_empty()
        {
            (state.opts.keys)
                .save(&provider.id, &provider.address, typed)
                .map_err(bad_input)?;
        }
        provider.keyless = key.is_none();
        let mut config = Config::load(&state.opts.grace_home)?;
        // The key of the one it replaces isn't needed any more.
        if provider.keyless && config.providers.get(&id).is_some_and(|old| !old.keyless) {
            state.opts.keys.remove(&id).map_err(bad_input)?;
        }
        config.ai = Some(id.clone());
        config.providers.insert(id, provider);
        config.save(&state.opts.grace_home)?;
        ais(&state).map(Json)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct Choice {
    /// `None` is "No AI".
    id: Option<String>,
}

pub(super) async fn choose(
    State(state): State<Shared>,
    Json(choice): Json<Choice>,
) -> ApiResult<Ais> {
    blocking_api(move || {
        let mut config = Config::load(&state.opts.grace_home)?;
        if let Some(id) = &choice.id
            && !config.providers.contains_key(id)
        {
            return Err(ApiError::NotFound);
        }
        config.ai = choice.id;
        config.save(&state.opts.grace_home)?;
        ais(&state).map(Json)
    })
    .await
}

/// Removes an AI, and its key from the keychain.
pub(super) async fn remove(State(state): State<Shared>, Path(id): Path<String>) -> ApiResult<Ais> {
    blocking_api(move || {
        let mut config = Config::load(&state.opts.grace_home)?;
        let Some(provider) = config.providers.remove(&id) else {
            return Err(ApiError::NotFound);
        };
        if provider.kind != Kind::Ollama && !provider.keyless {
            state.opts.keys.remove(&id).map_err(bad_input)?;
        }
        config.ai = config.ai.filter(|chosen| *chosen != id);
        config.save(&state.opts.grace_home)?;
        ais(&state).map(Json)
    })
    .await
}
