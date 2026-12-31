//! Carrying on in another AI (spec §8.5): the API behind the Continue button,
//! the hand-off's page, and which tools Grace reads. The page copies the note
//! itself, and names a project, a tool or a mark: Grace makes the link that
//! opens the other app.

use super::rules::{bad_input, project};
use super::{ApiError, ApiResult, Shared, blocking, blocking_api};
use crate::config::Config;
use crate::discover::{self, Reader};
use crate::handoff::{self, Arrival, Handoff, Plan, Started};
use crate::open_in::{self, App};
use crate::resume::ProjectRef;
use crate::store::Store;
use crate::{Redactor, ToolId, scan, timefmt};
use anyhow::anyhow;
use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};

pub(super) async fn tools(State(state): State<Shared>) -> ApiResult<Vec<Reader>> {
    let env = state.opts.discovery.clone();
    let readers =
        blocking(move || Ok(discover::readers(&env, &Config::load(&env.grace_home)?))).await?;
    Ok(Json(readers))
}

#[derive(Debug, Deserialize)]
pub(super) struct Wanted {
    to: ToolId,
    /// The last session with this AI, or else the last one of all.
    from: Option<ToolId>,
}

/// What it takes to carry on, before anything is written or opened.
pub(super) async fn preview(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Query(wanted): Query<Wanted>,
) -> ApiResult<Plan> {
    let (db, env) = (state.db_path(), state.opts.discovery.clone());
    blocking_api(move || {
        let store = Store::open(&db)?;
        let project = project(&store, id)?;
        let plan = handoff::plan(&store, &env, &project, wanted.to, wanted.from);
        plan.map(Json).map_err(bad_input)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct Start {
    to: ToolId,
    from: Option<ToolId>,
    /// Bring the rules along that wouldn't arrive.
    #[serde(default)]
    add_rules: bool,
}

/// Writes the note, from what the last session says by now.
pub(super) async fn start(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(start): Json<Start>,
) -> ApiResult<Started> {
    let (db, env) = (state.db_path(), state.opts.discovery.clone());
    blocking_api(move || {
        let mut store = Store::open(&db)?;
        // An older note is better than none.
        if let Err(err) = read_on(&mut store, &env) {
            eprintln!("Grace couldn't read new session data before a hand-off: {err:#}");
        }
        let project = project(&store, id)?;
        let Start {
            to,
            from,
            add_rules,
        } = start;
        let now = timefmt::now_ms();
        let started = handoff::start(&mut store, &env, &project, to, from, add_rules, now);
        started.map(Json).map_err(bad_input)
    })
    .await
}

fn read_on(store: &mut Store, env: &discover::DiscoveryEnv) -> anyhow::Result<()> {
    let config = Config::load(&env.grace_home)?;
    let adapters = scan::adapters_for(&config, env);
    let redactor = Redactor::new(config.redact_emails);
    scan::scan(store, &adapters, &redactor, &mut |_| {})?;
    Ok(())
}

/// A hand-off as its page shows it.
#[derive(Debug, Serialize)]
pub(super) struct HandoffView {
    #[serde(flatten)]
    handoff: Handoff,
    project: ProjectRef,
    /// Grace reads the other AI's sessions, so she can check what arrives.
    reads: bool,
    arrivals: Vec<Arrival>,
}

pub(super) async fn detail(
    State(state): State<Shared>,
    Path(mark): Path<String>,
) -> ApiResult<HandoffView> {
    let (db, env) = (state.db_path(), state.opts.discovery.clone());
    blocking_api(move || {
        let store = Store::open(&db)?;
        let handoff = handoff::get(&store, &mark)?.ok_or(ApiError::NotFound)?;
        let mut projects = store.list_projects()?.into_iter();
        let project = projects.find(|project| project.path == handoff.project_path);
        let project = project.ok_or(ApiError::NotFound)?;
        Ok(Json(HandoffView {
            project: ProjectRef {
                id: project.id,
                name: project.name,
                path: project.path,
            },
            reads: Config::load(&env.grace_home)?.tool_enabled(handoff.to_tool),
            arrivals: handoff::arrivals(&store, &handoff)?,
            handoff,
        }))
    })
    .await
}

#[derive(Debug, Serialize)]
pub(super) struct OpenedPage {
    /// `None` when there's none she knows how to open.
    app: Option<App>,
}

/// Opens Codex's list of hooks, where the person presses Trust for Grace's.
pub(super) async fn open_codex_hooks(State(state): State<Shared>) -> ApiResult<OpenedPage> {
    let env = state.opts.discovery.clone();
    blocking_api(move || {
        let Some(codex) = open_in::find(ToolId::Codex, &env) else {
            return Ok(Json(OpenedPage { app: None }));
        };
        let page = codex.hooks_page();
        if let Err(err) = page.start() {
            eprintln!("Grace couldn't open Codex's hooks: {err:#}");
            let app = page.app.display_name();
            return Err(ApiError::Internal(anyhow!(
                "Grace couldn't open {app}. Open it yourself, then Codex's settings, and Hooks there."
            )));
        }
        Ok(Json(OpenedPage {
            app: Some(page.app),
        }))
    })
    .await
}

/// The app that Grace opened, and whether the note went with it.
#[derive(Debug, Serialize)]
pub(super) struct Opened {
    /// `None` when there's none she knows how to open.
    app: Option<App>,
    filled: bool,
}

pub(super) async fn open(
    State(state): State<Shared>,
    Path(mark): Path<String>,
) -> ApiResult<Opened> {
    let (db, env) = (state.db_path(), state.opts.discovery.clone());
    blocking_api(move || {
        let handoff = handoff::get(&Store::open(&db)?, &mark)?.ok_or(ApiError::NotFound)?;
        let Some(opening) = handoff::opening(&env, &handoff) else {
            return Ok(Json(Opened {
                app: None,
                filled: false,
            }));
        };
        if let Err(err) = opening.start() {
            eprintln!("Grace couldn't open an app for a hand-off: {err:#}");
            let app = opening.app.display_name();
            return Err(ApiError::Internal(anyhow!(
                "Grace couldn't open {app}. Open it yourself, and paste the note."
            )));
        }
        Ok(Json(Opened {
            app: Some(opening.app),
            filled: opening.filled,
        }))
    })
    .await
}
