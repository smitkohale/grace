//! Projects, rules, the delivery check and changes (M1): the API behind setup
//! steps 3–4, the Rules tab and Connections.

use super::{ApiError, ApiResult, Shared, blocking, blocking_api};
use crate::changes::{self, Change};
use crate::keep::{self, Decision, ImportedRule, Keep, Rule};
use crate::manifest::{self, Manifest};
use crate::store::{ProjectRow, SessionQuery, SessionRow, Store};
use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};
use std::path::{Path as FsPath, PathBuf};

#[derive(Debug, Serialize)]
pub(super) struct ProjectSummary {
    id: i64,
    name: String,
    path: String,
    /// The folder is on this computer (sessions can name moved or deleted ones).
    exists: bool,
    has_rules: bool,
    rules: usize,
    sessions: i64,
    last_active_at: Option<String>,
}

fn summary(row: ProjectRow) -> ProjectSummary {
    let folder = PathBuf::from(&row.path);
    let rules = Keep::load(&folder)
        .ok()
        .flatten()
        .and_then(|keep| keep.rules().ok());
    ProjectSummary {
        exists: folder.is_dir(),
        has_rules: rules.is_some(),
        rules: rules.map_or(0, |rules| rules.len()),
        id: row.id,
        name: row.name,
        path: row.path,
        sessions: row.sessions,
        last_active_at: row.last_active_at,
    }
}

fn project(store: &Store, id: i64) -> Result<ProjectRow, ApiError> {
    store.project(id)?.ok_or(ApiError::NotFound)
}

fn existing_keep(folder: &FsPath) -> Result<Keep, ApiError> {
    Keep::load(folder)?
        .ok_or_else(|| ApiError::BadRequest("Set up rules for this project first.".into()))
}

/// Rule edits fail on bad input (no words, unknown ID): that's the caller's to fix.
fn bad_input(err: anyhow::Error) -> ApiError {
    ApiError::BadRequest(format!("{err:#}"))
}

pub(super) async fn list_projects(State(state): State<Shared>) -> ApiResult<Vec<ProjectSummary>> {
    let db = state.db_path();
    let rows = blocking(move || Store::open(&db)?.list_projects()).await?;
    Ok(Json(rows.into_iter().map(summary).collect()))
}

#[derive(Debug, Serialize)]
pub(super) struct ProjectRules {
    has_rules: bool,
    keep_path: String,
    rules: Vec<Rule>,
    decisions: Vec<Decision>,
    /// Before setup: rules found in AGENTS.md and CLAUDE.md, ready to tick.
    suggested: Vec<ImportedRule>,
}

pub(super) async fn project_rules(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<ProjectRules> {
    let db = state.db_path();
    let rules = blocking_api(move || {
        let row = match Store::open(&db)?.project(id)? {
            Some(row) => row,
            None => return Ok(None),
        };
        let folder = PathBuf::from(&row.path);
        let keep_path = Keep::path_for(&folder).display().to_string();
        Ok(Some(match Keep::load(&folder)? {
            Some(keep) => ProjectRules {
                has_rules: true,
                keep_path,
                rules: keep.rules()?,
                decisions: keep.decisions()?,
                suggested: Vec::new(),
            },
            None => ProjectRules {
                has_rules: false,
                keep_path,
                rules: Vec::new(),
                decisions: Vec::new(),
                suggested: keep::suggested_rules(&folder),
            },
        }))
    })
    .await?;
    rules.map(Json).ok_or(ApiError::NotFound)
}

#[derive(Debug, Deserialize)]
pub(super) struct NewRule {
    id: Option<String>,
    text: String,
    #[serde(default)]
    pinned: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct Setup {
    rules: Vec<NewRule>,
}

pub(super) async fn setup_rules(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(setup): Json<Setup>,
) -> ApiResult<Vec<Rule>> {
    let db = state.db_path();
    blocking_api(move || {
        let row = project(&Store::open(&db)?, id)?;
        let folder = PathBuf::from(&row.path);
        if Keep::load(&folder)?.is_some() {
            return Err(ApiError::Conflict(
                "This project already has rules. Change them on its Rules tab.".into(),
            ));
        }
        let wanted: Vec<(Option<String>, String, bool)> = setup
            .rules
            .into_iter()
            .map(|rule| (rule.id, rule.text, rule.pinned))
            .collect();
        let keep = keep::create_with(&folder, &row.name, &wanted).map_err(bad_input)?;
        keep.save()?;
        Ok(Json(keep.rules()?))
    })
    .await
}

pub(super) async fn add_rule(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(rule): Json<NewRule>,
) -> ApiResult<Rule> {
    let db = state.db_path();
    blocking_api(move || {
        let row = project(&Store::open(&db)?, id)?;
        let mut keep = existing_keep(FsPath::new(&row.path))?;
        let new_id = keep.add_rule(&rule.text, rule.pinned).map_err(bad_input)?;
        keep.save()?;
        let saved = keep.rules()?.into_iter().find(|r| r.id == new_id);
        saved.map(Json).ok_or(ApiError::NotFound)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct RuleEdit {
    text: Option<String>,
    pinned: Option<bool>,
}

pub(super) async fn update_rule(
    State(state): State<Shared>,
    Path((id, rule_id)): Path<(i64, String)>,
    Json(edit): Json<RuleEdit>,
) -> ApiResult<Rule> {
    let db = state.db_path();
    blocking_api(move || {
        let row = project(&Store::open(&db)?, id)?;
        let mut keep = existing_keep(FsPath::new(&row.path))?;
        let rule = keep
            .update_rule(&rule_id, edit.text.as_deref(), edit.pinned)
            .map_err(bad_input)?;
        keep.save()?;
        Ok(Json(rule))
    })
    .await
}

#[derive(Debug, Serialize)]
pub(super) struct SessionCheck {
    session: CheckedSession,
    manifest: Manifest,
}

#[derive(Debug, Serialize)]
struct CheckedSession {
    id: i64,
    session_id: String,
    title: Option<String>,
    last_active_at: Option<String>,
}

fn check(store: &Store, session: SessionRow) -> Result<SessionCheck, ApiError> {
    let Some(project_path) = session.project_path.clone() else {
        return Err(ApiError::BadRequest(
            "This session isn't linked to a project folder.".into(),
        ));
    };
    let folder = PathBuf::from(project_path);
    let rules = existing_keep(&folder)?.rules()?;
    let found = manifest::check_session(store, session.id, &rules, Some(&folder))?;
    manifest::save(store, &found)?;
    Ok(SessionCheck {
        session: CheckedSession {
            id: session.id,
            session_id: session.session_id,
            title: session.title,
            last_active_at: session.last_active_at,
        },
        manifest: found,
    })
}

/// The delivery check for the project's most recent session.
pub(super) async fn project_manifest(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<SessionCheck> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        let row = project(&store, id)?;
        let latest = store
            .list_sessions(&SessionQuery {
                project: Some(row.path.clone()),
                limit: 1,
                ..SessionQuery::default()
            })?
            .into_iter()
            .next()
            .ok_or(ApiError::NotFound)?;
        check(&store, latest).map(Json)
    })
    .await
}

pub(super) async fn session_manifest(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<SessionCheck> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        let session = store
            .list_sessions(&SessionQuery {
                limit: 100_000,
                ..SessionQuery::default()
            })?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(ApiError::NotFound)?;
        check(&store, session).map(Json)
    })
    .await
}

/// One file Grace would change to connect a project, shown before anything is written.
#[derive(Debug, Clone, Serialize)]
pub(super) struct PlannedChange {
    file: String,
    path: String,
    summary: String,
    /// The file as it is now; `None` when Grace would create it.
    before: Option<String>,
    after: String,
}

#[derive(Debug, Serialize)]
pub(super) struct ConnectPreview {
    changes: Vec<PlannedChange>,
}

fn planned(folder: &FsPath) -> Result<Vec<PlannedChange>, ApiError> {
    let rules = existing_keep(folder)?.rules()?;
    let mut planned = Vec::new();
    let agents = folder.join("AGENTS.md");
    let current = std::fs::read_to_string(&agents).ok();
    let after = keep::apply_block(current.as_deref(), &rules).map_err(bad_input)?;
    if current.as_deref() != Some(after.as_str()) {
        planned.push(PlannedChange {
            file: "AGENTS.md".into(),
            path: agents.display().to_string(),
            summary: format!(
                "{} a rules block with {} {} to AGENTS.md",
                if current
                    .as_deref()
                    .is_some_and(|text| text.contains("<!-- grace:begin"))
                {
                    "Update"
                } else {
                    "Add"
                },
                rules.len(),
                if rules.len() == 1 { "rule" } else { "rules" },
            ),
            before: current,
            after,
        });
    }
    let claude = folder.join("CLAUDE.md");
    if let Ok(text) = std::fs::read_to_string(&claude)
        && let Some(after) = keep::with_agents_import(&text)
    {
        planned.push(PlannedChange {
            file: "CLAUDE.md".into(),
            path: claude.display().to_string(),
            summary: "Add `@AGENTS.md` to CLAUDE.md, so Claude Code also loads AGENTS.md".into(),
            before: Some(text),
            after,
        });
    }
    Ok(planned)
}

pub(super) async fn connect_preview(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<ConnectPreview> {
    let db = state.db_path();
    blocking_api(move || {
        let row = project(&Store::open(&db)?, id)?;
        Ok(Json(ConnectPreview {
            changes: planned(FsPath::new(&row.path))?,
        }))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct ConnectRequest {
    /// Which of the previewed files to change: `AGENTS.md`, `CLAUDE.md`.
    files: Vec<String>,
}

/// Writes the chosen changes, each with a backup that can be undone.
pub(super) async fn connect_apply(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(request): Json<ConnectRequest>,
) -> ApiResult<Vec<Change>> {
    let db = state.db_path();
    let grace_home = state.opts.grace_home.clone();
    blocking_api(move || {
        let mut store = Store::open(&db)?;
        let row = project(&store, id)?;
        let mut applied = Vec::new();
        for change in planned(FsPath::new(&row.path))? {
            if !request.files.contains(&change.file) {
                continue;
            }
            let path = PathBuf::from(&change.path);
            if let Some(done) = changes::write_file(
                &mut store,
                &grace_home,
                &path,
                &change.after,
                &change.summary,
            )? {
                applied.push(done);
            }
        }
        Ok(Json(applied))
    })
    .await
}

pub(super) async fn list_changes(State(state): State<Shared>) -> ApiResult<Vec<Change>> {
    let db = state.db_path();
    Ok(Json(
        blocking(move || changes::list(&Store::open(&db)?)).await?,
    ))
}

pub(super) async fn undo_change(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<Change> {
    let db = state.db_path();
    blocking_api(move || {
        let mut store = Store::open(&db)?;
        if !changes::list(&store)?.iter().any(|change| change.id == id) {
            return Err(ApiError::NotFound);
        }
        // Refusals (already undone, edited since) are for the person to read.
        changes::undo(&mut store, id)
            .map(Json)
            .map_err(|err| ApiError::Conflict(format!("{err:#}")))
    })
    .await
}
