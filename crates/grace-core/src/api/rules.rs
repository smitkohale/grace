//! Projects, rules, the delivery check and changes (M1): the API behind setup
//! steps 3–4, the Rules tab and Connections. From M2, each rule's check and
//! block, and undoing a group of changes.

use super::{ApiError, ApiResult, Shared, blocking, blocking_api};
use crate::ToolId;
use crate::briefs;
use crate::changes::{self, Change};
use crate::checks::{self, Check, CheckKind};
use crate::claude_settings::{self, HookPlan};
use crate::connect::{self, PlannedChange};
use crate::fixes::{self, AppliedSwitch, SwitchPlan};
use crate::hook::SelfTestResult;
use crate::hooklog;
use crate::hooks::Runs;
use crate::incidents::{self, IncidentState};
use crate::keep::{self, Decision, ImportedRule, Keep, Rule};
use crate::manifest::{self, Manifest};
use crate::store::{ProjectRow, SessionQuery, SessionRow, Store};
use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};
use std::path::{Path as FsPath, PathBuf};

/// The week that "blocked this week" counts.
const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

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
    last_tool: Option<ToolId>,
}

fn summary(row: ProjectRow) -> ProjectSummary {
    let folder = PathBuf::from(&row.path);
    let keep = Keep::load(&folder);
    ProjectSummary {
        exists: folder.is_dir(),
        // A file that can't be read is still there. The pages that open it say
        // what's wrong, where "no rules yet" would be untrue.
        has_rules: !matches!(keep, Ok(None)),
        rules: keep
            .ok()
            .flatten()
            .and_then(|keep| keep.rules().ok())
            .map_or(0, |rules| rules.len()),
        id: row.id,
        name: row.name,
        path: row.path,
        sessions: row.sessions,
        last_active_at: row.last_active_at,
        last_tool: row.last_tool,
    }
}

pub(super) fn project(store: &Store, id: i64) -> Result<ProjectRow, ApiError> {
    store.project(id)?.ok_or(ApiError::NotFound)
}

fn existing_keep(folder: &FsPath) -> Result<Keep, ApiError> {
    Keep::load(folder)?
        .ok_or_else(|| ApiError::BadRequest("Set up rules for this project first.".into()))
}

/// Rule edits fail on bad input (no words, unknown ID): that's the caller's to fix.
pub(super) fn bad_input(err: anyhow::Error) -> ApiError {
    ApiError::BadRequest(format!("{err:#}"))
}

/// Whether each AI runs what the project has switched on.
#[derive(Debug, Serialize)]
pub(super) struct ProjectHooks {
    blocks: Vec<Runs>,
    note: Vec<Runs>,
}

pub(super) async fn project_hooks(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<ProjectHooks> {
    blocking_api(move || {
        let project = project(&Store::open(&state.db_path())?, id)?;
        let (hooks, folder) = (state.hooks()?, FsPath::new(&project.path));
        Ok(Json(ProjectHooks {
            blocks: hooks.blocks(folder)?,
            note: hooks.notes(folder)?,
        }))
    })
    .await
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
    rules: Vec<RuleView>,
    decisions: Vec<Decision>,
    /// Before setup: rules found in AGENTS.md and CLAUDE.md, ready to tick.
    suggested: Vec<ImportedRule>,
}

/// A rule on the Rules tab: with what Grace would check when it has no check,
/// how often its block refused a call this week, and its open problem.
#[derive(Debug, Serialize)]
pub(super) struct RuleView {
    #[serde(flatten)]
    rule: Rule,
    /// Grace's suggestion from the rule's words, for a rule without a check.
    suggested_check: Option<CheckKind>,
    /// Calls Grace's hook refused for this rule in the last 7 days.
    blocked_this_week: usize,
    /// The newest problem with this rule that isn't fixed.
    open_incident: Option<i64>,
}

fn rule_views(
    store: &Store,
    grace_home: &FsPath,
    project_path: &str,
    rules: Vec<Rule>,
) -> anyhow::Result<Vec<RuleView>> {
    let since = crate::timefmt::now_ms() - WEEK_MS;
    let log = hooklog::read_since(grace_home, since)?;
    let open: Vec<_> = incidents::list(store, Some(project_path))?
        .into_iter()
        .filter(|incident| incident.state == IncidentState::Open)
        .collect();
    Ok(rules
        .into_iter()
        .map(|rule| RuleView {
            suggested_check: match rule.check {
                Some(_) => None,
                None => checks::suggest(&rule.text),
            },
            blocked_this_week: log.blocked(project_path, &rule.id, since),
            open_incident: open
                .iter()
                .filter(|incident| incident.rule_id == rule.id)
                .map(|incident| incident.id)
                .max(),
            rule,
        })
        .collect())
}

pub(super) async fn project_rules(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<ProjectRules> {
    let db = state.db_path();
    let grace_home = state.opts.grace_home.clone();
    let rules = blocking_api(move || {
        let store = Store::open(&db)?;
        let row = match store.project(id)? {
            Some(row) => row,
            None => return Ok(None),
        };
        let folder = PathBuf::from(&row.path);
        let keep_path = Keep::path_for(&folder).display().to_string();
        Ok(Some(match Keep::load(&folder)? {
            Some(keep) => ProjectRules {
                has_rules: true,
                keep_path,
                rules: rule_views(&store, &grace_home, &row.path, keep.rules()?)?,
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
    tool: ToolId,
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
            tool: session.tool,
            title: session.title,
            last_active_at: session.last_active_at,
        },
        manifest: found,
    })
}

/// The delivery check for the project's last session with each AI, the latest
/// one first. One that can't be checked doesn't hide the other.
pub(super) async fn project_manifest(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<Vec<SessionCheck>> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        let row = project(&store, id)?;
        let mut sessions = Vec::new();
        for tool in [ToolId::ClaudeCode, ToolId::Codex, ToolId::Antigravity] {
            sessions.extend(store.list_sessions(&SessionQuery {
                project: Some(row.path.clone()),
                tool: Some(tool),
                limit: 1,
                ..SessionQuery::default()
            })?);
        }
        sessions.sort_by(|a, b| b.last_active_at.cmp(&a.last_active_at));
        let mut checks = Vec::new();
        let mut failed = None;
        for session in sessions {
            match check(&store, session) {
                Ok(found) => checks.push(found),
                Err(err) => failed = failed.or(Some(err)),
            }
        }
        match failed {
            Some(err) if checks.is_empty() => Err(err),
            _ => Ok(Json(checks)),
        }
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
        let session = store.session(id)?.ok_or(ApiError::NotFound)?;
        check(&store, session).map(Json)
    })
    .await
}

#[derive(Debug, Serialize)]
pub(super) struct ConnectPreview {
    changes: Vec<PlannedChange>,
}

/// A project without rules, or a broken rules file, is the person's to fix.
fn planned(folder: &FsPath) -> Result<Vec<PlannedChange>, ApiError> {
    connect::planned(folder).map_err(bad_input)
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
            if let Some(done) = changes::write(
                &mut store,
                &grace_home,
                &changes::Write {
                    path: &path,
                    contents: &change.after,
                    summary: &change.summary,
                    group: None,
                    structural: change.structural.clone(),
                },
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
    let grace_home = state.opts.grace_home.clone();
    blocking_api(move || {
        let mut store = Store::open(&db)?;
        if !changes::list(&store)?.iter().any(|change| change.id == id) {
            return Err(ApiError::NotFound);
        }
        // Refusals (already undone, edited since) are for the person to read.
        let undone = changes::undo(&mut store, &grace_home, id)
            .map_err(|err| ApiError::Conflict(format!("{err:#}")))?;
        briefs::refresh_or_log(&store, &grace_home);
        Ok(Json(undone))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct CheckEdit {
    /// The new check; `null` removes it.
    check: Option<CheckKind>,
}

/// Changes or removes a rule's check under Advanced. The block stays as it
/// is: while it's on, a change that would need Grace's hooks changed too
/// (removing the check, or checking other tools) waits until it's off.
pub(super) async fn set_check(
    State(state): State<Shared>,
    Path((id, rule_id)): Path<(i64, String)>,
    Json(edit): Json<CheckEdit>,
) -> ApiResult<Rule> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        let row = project(&store, id)?;
        let mut keep = existing_keep(FsPath::new(&row.path))?;
        let before = keep.rules()?;
        let rule = before
            .iter()
            .find(|rule| rule.id == rule_id)
            .ok_or_else(|| ApiError::BadRequest(format!("This project has no rule {rule_id}.")))?;
        let block = rule.check.as_ref().is_some_and(|check| check.block);
        let check = edit.check.map(|kind| Check { kind, block });
        let saved = keep.set_check(&rule_id, check.as_ref()).map_err(bad_input)?;
        let hooks = |rules: &[Rule]| claude_settings::plan_for(rules, &HookPlan::default());
        if block && hooks(&keep.rules()?) != hooks(&before) {
            return Err(ApiError::Conflict(match check {
                None => format!("{rule_id}'s block is on. Turn it off first, then remove the check."),
                Some(_) => format!(
                    "{rule_id}'s block is on, and this check looks at other tools, so Grace's safety check would have to change too. Turn the block off first, then change the check."
                ),
            }));
        }
        keep.save()?;
        // Saved; if this fails, the next scan dates the check by keep.toml's
        // modified time instead.
        let _ = incidents::record_keep(&store, &row.path);
        Ok(Json(saved))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct SwitchQuery {
    pub(super) on: bool,
}

/// What turning a rule's block on or off would change, before anything is
/// written.
pub(super) async fn block_preview(
    State(state): State<Shared>,
    Path((id, rule_id)): Path<(i64, String)>,
    Query(query): Query<SwitchQuery>,
) -> ApiResult<SwitchPlan> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        let row = project(&store, id)?;
        let folder = FsPath::new(&row.path);
        fixes::plan_block(&store, &state.hooks()?, folder, &rule_id, query.on)
            .map(Json)
            .map_err(bad_input)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct SwitchRequest {
    pub(super) on: bool,
    /// Which optional previewed files to change, such as `.gitignore`.
    #[serde(default)]
    pub(super) files: Vec<String>,
}

/// Turns a rule's block on or off as one group of changes, undone together.
pub(super) async fn block_apply(
    State(state): State<Shared>,
    Path((id, rule_id)): Path<(i64, String)>,
    Json(request): Json<SwitchRequest>,
) -> ApiResult<AppliedSwitch> {
    blocking_api(move || {
        let mut store = Store::open(&state.db_path())?;
        let row = project(&store, id)?;
        fixes::apply_block(
            &mut store,
            &state.hooks()?,
            FsPath::new(&row.path),
            &rule_id,
            request.on,
            &request.files,
        )
        .map(Json)
        .map_err(bad_input)
    })
    .await
}

/// Groups of changes made together, such as one Fix it, newest first, each
/// with its changes.
pub(super) async fn list_groups(State(state): State<Shared>) -> ApiResult<Vec<changes::Group>> {
    let db = state.db_path();
    Ok(Json(
        blocking(move || changes::groups(&Store::open(&db)?)).await?,
    ))
}

/// Undoes a group of changes, such as one Fix it, together.
pub(super) async fn undo_group(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<Vec<Change>> {
    let db = state.db_path();
    let grace_home = state.opts.grace_home.clone();
    blocking_api(move || {
        let mut store = Store::open(&db)?;
        if !changes::groups(&store)?.iter().any(|group| group.id == id) {
            return Err(ApiError::NotFound);
        }
        // Refusals (already undone, edited since) are for the person to read.
        let undone = changes::undo_group(&mut store, &grace_home, id)
            .map_err(|err| ApiError::Conflict(format!("{err:#}")))?;
        briefs::refresh_or_log(&store, &grace_home);
        Ok(Json(undone))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct SelfTestRequest {
    project_id: i64,
}

/// Runs each block's sample call through Grace's hook as the AI would.
pub(super) async fn self_test(
    State(state): State<Shared>,
    Json(request): Json<SelfTestRequest>,
) -> ApiResult<Vec<SelfTestResult>> {
    let db = state.db_path();
    let grace_home = state.opts.grace_home.clone();
    blocking_api(move || {
        let row = project(&Store::open(&db)?, request.project_id)?;
        let folder = PathBuf::from(&row.path);
        existing_keep(&folder)?;
        claude_settings::self_test(&folder, &grace_home)
            .map(Json)
            .map_err(bad_input)
    })
    .await
}
