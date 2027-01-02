//! Which AIs can ask Grace (spec §8.5): the switches on Connections.

use super::rules::{SwitchQuery, SwitchRequest, bad_input};
use super::{ApiError, ApiResult, Shared, blocking_api};
use crate::config::Config;
use crate::discover;
use crate::fixes::{AppliedSwitch, SwitchPlan};
use crate::store::Store;
use crate::{ToolId, antigravity_settings, ask};
use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub(super) struct Asker {
    tool: ToolId,
    name: String,
    on: bool,
}

/// The AIs on this computer that could ask Grace. One whose settings she
/// can't read counts as off; switching it on says why it won't work.
pub(super) async fn list(State(state): State<Shared>) -> ApiResult<Vec<Asker>> {
    blocking_api(move || {
        let env = &state.opts.discovery;
        let readers = discover::readers(env, &Config::load(&state.opts.grace_home)?);
        let here = readers.into_iter().filter(|reader| reader.found);
        let askers = here
            .filter(|reader| can_ask(reader.tool))
            .map(|reader| Asker {
                on: ask::is_on(env, reader.tool).unwrap_or(false),
                tool: reader.tool,
                name: reader.name,
            });
        Ok(Json(askers.collect()))
    })
    .await
}

fn can_ask(tool: ToolId) -> bool {
    matches!(
        tool,
        ToolId::ClaudeCode | ToolId::Codex | ToolId::Antigravity
    )
}

fn asker(tool: ToolId) -> Result<ToolId, ApiError> {
    can_ask(tool).then_some(tool).ok_or(ApiError::NotFound)
}

pub(super) async fn preview(
    State(state): State<Shared>,
    Path(tool): Path<ToolId>,
    Query(query): Query<SwitchQuery>,
) -> ApiResult<SwitchPlan> {
    blocking_api(move || {
        let plan = ask::plan(
            &state.opts.discovery,
            &state.hooks()?,
            asker(tool)?,
            query.on,
        );
        plan.map(Json).map_err(bad_input)
    })
    .await
}

pub(super) async fn apply(
    State(state): State<Shared>,
    Path(tool): Path<ToolId>,
    Json(request): Json<SwitchRequest>,
) -> ApiResult<AppliedSwitch> {
    blocking_api(move || {
        let tool = asker(tool)?;
        let mut store = Store::open(&state.db_path())?;
        let (env, hooks) = (&state.opts.discovery, state.hooks()?);
        let applied = ask::apply(&mut store, env, &hooks, tool, request.on);
        applied.map(Json).map_err(bad_input)
    })
    .await
}

/// Grace's hooks in Antigravity's settings: what turning them on or off would
/// change. Nothing to change means that they're so already.
pub(super) async fn preview_antigravity_hooks(
    State(state): State<Shared>,
    Query(query): Query<SwitchQuery>,
) -> ApiResult<SwitchPlan> {
    blocking_api(move || {
        let env = &state.opts.discovery;
        let plan = antigravity_settings::plan(env, &state.hooks()?, query.on);
        plan.map(Json).map_err(bad_input)
    })
    .await
}

pub(super) async fn apply_antigravity_hooks(
    State(state): State<Shared>,
    Json(request): Json<SwitchRequest>,
) -> ApiResult<AppliedSwitch> {
    blocking_api(move || {
        let mut store = Store::open(&state.db_path())?;
        let (env, hooks) = (&state.opts.discovery, state.hooks()?);
        let applied = antigravity_settings::apply(&mut store, env, &hooks, request.on);
        applied.map(Json).map_err(bad_input)
    })
    .await
}
