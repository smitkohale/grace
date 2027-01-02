//! Grace's local HTTP API (spec §7.2): one API for the desktop window and
//! `grace serve`. It answers only requests addressed to 127.0.0.1 or localhost,
//! requires a random token for `/api/*`, and allows only known origins.

use crate::Redactor;
use crate::config::{Config, ToolConfig};
use crate::discover::{self, DiscoveryEnv};
use crate::hooks::Hooks;
use crate::keys::Keys;
use crate::scan::{self, ScanReport};
use crate::store::{SessionQuery, Store};
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

mod ask;
mod beside;
mod chat;
mod extension;
mod handoffs;
mod incidents;
mod left_off;
mod memory;
mod moment;
mod ollama;
mod packs;
mod providers;
mod quick_check;
mod rules;
mod safe_stop;
mod scoreboard;
mod suggest;

pub use beside::Beside;

/// One file of the web UI, for `grace serve`.
pub struct UiFile {
    pub bytes: Cow<'static, [u8]>,
    pub mime: &'static str,
    /// The bytes are gzipped, for the browser to unpack.
    pub gzip: bool,
}

/// Looks up a UI file by path (`index.html`, `assets/app.js`, …).
pub type UiAssets = Arc<dyn Fn(&str) -> Option<UiFile> + Send + Sync>;

pub struct ApiOptions {
    pub grace_home: PathBuf,
    pub token: String,
    /// Origins besides the server itself that may call the API (the desktop window).
    pub allowed_origins: Vec<String>,
    pub discovery: DiscoveryEnv,
    /// The web UI to serve at `/`, if any.
    pub ui: Option<UiAssets>,
    /// Grace's CLI, which fixes and blocks copy into Grace's folder for
    /// the AIs' hooks to run; `None` uses the copy already there.
    pub cli: Option<PathBuf>,
    /// Where the keys of the AIs behind Ask Grace are.
    pub keys: &'static dyn Keys,
}

#[derive(Debug, Clone, Default, Serialize)]
struct ScanJob {
    running: bool,
    done: usize,
    total: usize,
    current: Option<String>,
    last: Option<ScanReport>,
    /// What looking for broken rules after the last scan turned up.
    found: Option<crate::incidents::Findings>,
    /// Why the last scan didn't finish, if it didn't.
    error: Option<String>,
}

impl ScanJob {
    /// A new scan. What the last one said stays until this one ends.
    fn start(&mut self) {
        self.running = true;
        self.done = 0;
        self.total = 0;
        self.current = None;
    }
}

struct AppState {
    opts: ApiOptions,
    scan: Mutex<ScanJob>,
    /// Ask Grace's answers that are on their way.
    answers: chat::Answers,
    /// The Quick checks that are being asked, and how they went.
    checks: quick_check::Checks,
    /// Searches for the moment an AI was going to break a rule.
    searches: moment::Searches,
    /// The Ollama proxy, which runs beside the API when it's on.
    ollama: crate::ollama_switch::Switch,
    /// What the browser extension talks to, on an address of its own.
    extension: extension::Extension,
}

impl AppState {
    fn job(&self) -> MutexGuard<'_, ScanJob> {
        self.scan
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn db_path(&self) -> PathBuf {
        self.opts.grace_home.join("grace.db")
    }

    /// Where Grace's hooks go, by her settings as they are now.
    fn hooks(&self) -> anyhow::Result<Hooks> {
        let config = Config::load(&self.opts.grace_home)?;
        let (env, cli) = (&self.opts.discovery, self.opts.cli.clone());
        Ok(Hooks::new(env, &config, cli))
    }
}

type Shared = Arc<AppState>;

/// A random 256-bit token, hex-encoded.
pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the operating system's random number generator works");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn router(opts: ApiOptions) -> Router {
    router_with(opts, Beside::default())
}

/// The same, and says where what runs beside the API listens and whom it
/// tells. Starts what's switched on.
pub fn router_with(opts: ApiOptions, beside: Beside) -> Router {
    let state: Shared = Arc::new(AppState {
        ollama: beside.ollama(&opts),
        extension: extension::Extension::new(beside.extension),
        opts,
        scan: Mutex::new(ScanJob::default()),
        answers: chat::Answers::default(),
        checks: quick_check::Checks::default(),
        searches: moment::Searches::new(&beside),
    });
    beside::start(&state);
    Router::new()
        .route("/api/health", get(health))
        .route("/api/doctor", get(doctor))
        .route("/api/tools", get(handoffs::tools))
        .route("/api/ask", get(ask::list))
        .route("/api/ask/{tool}", post(ask::apply))
        .route("/api/ask/{tool}/preview", get(ask::preview))
        .route(
            "/api/antigravity/hooks",
            get(ask::preview_antigravity_hooks).post(ask::apply_antigravity_hooks),
        )
        .route(
            "/api/chat",
            get(chat::list).post(chat::ask).delete(chat::clear),
        )
        .route("/api/chat/{id}", get(chat::one))
        .route("/api/chat/{id}/send", post(chat::send))
        .route("/api/chat/{id}/stop", post(chat::stop))
        .route("/api/chat/{id}/changes/{at}", put(chat::set_change))
        .route("/api/ai", get(providers::list))
        .route("/api/ai/use", put(providers::choose))
        .route("/api/ai/{id}/models", post(providers::models))
        .route(
            "/api/ai/{id}",
            put(providers::save).delete(providers::remove),
        )
        .route("/api/suggest", post(suggest::suggest))
        .route("/api/scoreboard", get(scoreboard::scoreboard))
        .route("/api/config", get(get_config).put(put_config))
        .route("/api/scan", get(scan_status).post(start_scan))
        .route("/api/sessions", get(list_sessions))
        .route(
            "/api/sessions/{id}",
            get(session_detail).delete(ollama::delete_chat),
        )
        .route("/api/sessions/{id}/requests", get(ollama::requests))
        .route("/api/extension", get(extension::get))
        .route(
            "/api/extension/code",
            post(extension::show_code).delete(extension::hide_code),
        )
        .route("/api/extension/browsers/{id}", delete(extension::unpair))
        .route("/api/ollama", get(ollama::get).put(ollama::put))
        .route("/api/ollama/cloud", put(ollama::answer))
        .route("/api/sessions/{id}/manifest", get(rules::session_manifest))
        .route("/api/sessions/{id}/flags", post(incidents::flag))
        .route("/api/home", get(left_off::home))
        .route("/api/projects/{id}/overview", get(left_off::overview))
        .route(
            "/api/projects/{id}/tasks",
            get(left_off::list_tasks).post(left_off::add_task),
        )
        .route(
            "/api/projects/{id}/tasks/{task}",
            patch(left_off::update_task).delete(left_off::delete_task),
        )
        .route(
            "/api/projects/{id}/tasks/{task}/restore",
            post(left_off::restore_task),
        )
        .route("/api/projects/{id}/uncommitted", get(left_off::uncommitted))
        .route(
            "/api/projects/{id}/brief",
            get(left_off::brief).post(left_off::brief_apply),
        )
        .route(
            "/api/projects/{id}/brief/preview",
            get(left_off::brief_preview),
        )
        .route(
            "/api/projects/{id}/handoff",
            get(handoffs::preview).post(handoffs::start),
        )
        .route("/api/handoffs/{mark}", get(handoffs::detail))
        .route("/api/handoffs/{mark}/open", post(handoffs::open))
        .route("/api/codex/hooks/open", post(handoffs::open_codex_hooks))
        .route("/api/profile", get(packs::profile).put(packs::save_profile))
        .route("/api/projects/{id}/pack", get(packs::pack))
        .route("/api/projects", get(rules::list_projects))
        .route("/api/projects/{id}/hooks", get(rules::project_hooks))
        .route(
            "/api/projects/{id}/rules",
            get(rules::project_rules).post(rules::add_rule),
        )
        .route("/api/projects/{id}/rules/setup", post(rules::setup_rules))
        .route(
            "/api/projects/{id}/rules/{rule_id}",
            put(rules::update_rule),
        )
        .route(
            "/api/projects/{id}/rules/{rule_id}/check",
            put(rules::set_check),
        )
        .route(
            "/api/projects/{id}/rules/{rule_id}/block",
            get(rules::block_preview).post(rules::block_apply),
        )
        .route("/api/projects/{id}/manifest", get(rules::project_manifest))
        .route(
            "/api/projects/{id}/connect",
            get(rules::connect_preview).post(rules::connect_apply),
        )
        .route("/api/projects/{id}/memory", get(memory::look))
        .route(
            "/api/projects/{id}/memory/{key}/removal",
            get(memory::removal).post(memory::remove),
        )
        .route(
            "/api/projects/{id}/memory/{key}/dismissed",
            put(memory::dismiss),
        )
        .route(
            "/api/projects/{id}/quick-check",
            get(quick_check::recent).post(quick_check::ask),
        )
        .route("/api/projects/{id}/quick-check/now", get(quick_check::now))
        .route(
            "/api/projects/{id}/quick-check/stop",
            post(quick_check::stop),
        )
        .route(
            "/api/projects/{id}/quick-check/plan",
            post(quick_check::plan),
        )
        .route("/api/changes", get(rules::list_changes))
        .route("/api/changes/{id}/undo", post(rules::undo_change))
        .route("/api/change-groups", get(rules::list_groups))
        .route("/api/change-groups/{id}/undo", post(rules::undo_group))
        .route("/api/hooks/self-test", post(rules::self_test))
        .route("/api/incidents", get(incidents::list))
        .route("/api/incidents/{id}", get(incidents::detail))
        .route("/api/incidents/{id}/evidence", get(incidents::evidence))
        .route(
            "/api/incidents/{id}/fix",
            get(incidents::fix_preview).post(incidents::fix_apply),
        )
        .route(
            "/api/incidents/{id}/test/fine",
            post(incidents::test_is_fine),
        )
        .route("/api/incidents/{id}/report", post(incidents::save_report))
        .merge(safe_stop::routes())
        .merge(moment::routes())
        .fallback(ui_file)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

/// Serves `router` on `listener` until `shutdown` completes.
pub async fn run(
    listener: tokio::net::TcpListener,
    router: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await
}

// ----- access checks -----

fn is_local_host(host: &str) -> bool {
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or_default()
    } else {
        host.rsplit_once(':').map_or(host, |(name, _)| name)
    };
    matches!(name, "127.0.0.1" | "localhost" | "::1")
}

fn origin_allowed(opts: &ApiOptions, origin: &str, host: &str) -> bool {
    origin == format!("http://{host}")
        || opts.allowed_origins.iter().any(|allowed| allowed == origin)
}

fn token_matches(headers: &HeaderMap, token: &str) -> bool {
    let Some(given) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
    else {
        return false;
    };
    // Constant-time comparison.
    given.len() == token.len()
        && given
            .bytes()
            .zip(token.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

fn with_cors(mut response: Response, origin: Option<&str>) -> Response {
    if let Some(origin) = origin.and_then(|o| HeaderValue::from_str(o).ok()) {
        let headers = response.headers_mut();
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("authorization, content-type"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("600"),
        );
    }
    response
}

fn plain(status: StatusCode, message: &'static str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

async fn guard(State(state): State<Shared>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    if !is_local_host(&host) {
        return plain(
            StatusCode::FORBIDDEN,
            "Grace only answers requests sent to 127.0.0.1.",
        );
    }
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    if let Some(origin) = &origin
        && !origin_allowed(&state.opts, origin, &host)
    {
        return plain(
            StatusCode::FORBIDDEN,
            "This page isn't allowed to talk to Grace.",
        );
    }
    if request.method() == Method::OPTIONS {
        return with_cors(StatusCode::NO_CONTENT.into_response(), origin.as_deref());
    }
    if request.uri().path().starts_with("/api/") && !token_matches(headers, &state.opts.token) {
        let response = plain(StatusCode::UNAUTHORIZED, "Missing or wrong Grace token.");
        return with_cors(response, origin.as_deref());
    }
    let response = next.run(request).await;
    with_cors(response, origin.as_deref())
}

// ----- errors -----

enum ApiError {
    NotFound,
    /// The request can't be done as asked; the message says why, in plain words.
    BadRequest(String),
    /// It would undo or overwrite something; the message says what.
    Conflict(String),
    Internal(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(err: E) -> Self {
        ApiError::Internal(err.into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            ApiError::NotFound => plain(StatusCode::NOT_FOUND, "Not found."),
            ApiError::BadRequest(message) => {
                (StatusCode::BAD_REQUEST, Json(json!({ "error": message }))).into_response()
            }
            ApiError::Conflict(message) => {
                (StatusCode::CONFLICT, Json(json!({ "error": message }))).into_response()
            }
            ApiError::Internal(err) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("{err:#}") })),
            )
                .into_response(),
        }
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

/// Runs blocking work (files, SQLite) off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    Ok(tokio::task::spawn_blocking(work).await??)
}

/// Like [`blocking`], for work that can already tell a bad request apart.
async fn blocking_api<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| ApiError::Internal(err.into()))?
}

// ----- handlers -----

async fn health() -> Json<serde_json::Value> {
    Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
}

async fn doctor(State(state): State<Shared>) -> ApiResult<discover::DoctorReport> {
    let env = state.opts.discovery.clone();
    Ok(Json(blocking(move || Ok(discover::doctor(&env))).await?))
}

async fn get_config(State(state): State<Shared>) -> ApiResult<Config> {
    let home = state.opts.grace_home.clone();
    Ok(Json(blocking(move || Config::load(&home)).await?))
}

#[derive(Debug, Deserialize)]
struct ConfigPatch {
    onboarding_done: Option<bool>,
    redact_emails: Option<bool>,
    tools: Option<BTreeMap<String, ToolConfig>>,
}

async fn put_config(
    State(state): State<Shared>,
    Json(patch): Json<ConfigPatch>,
) -> ApiResult<Config> {
    let home = state.opts.grace_home.clone();
    let config = blocking(move || {
        let mut config = Config::load(&home)?;
        if let Some(done) = patch.onboarding_done {
            config.onboarding_done = done;
        }
        if let Some(redact) = patch.redact_emails {
            config.redact_emails = redact;
        }
        if let Some(tools) = patch.tools {
            config.tools.extend(tools);
        }
        config.save(&home)?;
        Ok(config)
    })
    .await?;
    Ok(Json(config))
}

async fn scan_status(State(state): State<Shared>) -> Json<ScanJob> {
    Json(state.job().clone())
}

async fn start_scan(State(state): State<Shared>) -> Response {
    {
        let mut job = state.job();
        if job.running {
            return Json(json!({ "started": false, "running": true })).into_response();
        }
        job.start();
    }
    let worker = state.clone();
    tokio::task::spawn_blocking(move || run_scan(&worker));
    (StatusCode::ACCEPTED, Json(json!({ "started": true }))).into_response()
}

/// Reads new session data, checks whether the rules reached each project's
/// latest session and came along in its hand-offs, looks for rules it broke,
/// then writes the briefs for new sessions. A crash ends the job with an error, so the next scan can start.
/// What went wrong is logged as well as shown.
fn run_scan(state: &AppState) {
    let result = crate::panics::caught(|| -> anyhow::Result<(ScanReport, anyhow::Result<_>)> {
        let config = Config::load(&state.opts.grace_home)?;
        let mut store = Store::open(&state.db_path())?;
        let adapters = scan::adapters_for(&config, &state.opts.discovery);
        let redactor = Redactor::new(config.redact_emails);
        let report = scan::scan(&mut store, &adapters, &redactor, &mut |progress| {
            let mut job = state.job();
            job.done = progress.done;
            job.total = progress.total;
            job.current = progress.current.clone();
        })?;
        crate::manifest::check_latest(&store)?;
        crate::handoff::look_for_lost(&store)?;
        let found = crate::panics::caught(|| {
            crate::incidents::find_breaks(&mut store, &state.opts.grace_home)
        });
        crate::memory_watch::check_or_log(&store, &config, &state.opts.discovery);
        crate::briefs::refresh_or_log(&store, &state.opts.grace_home);
        crate::saved_tests::check_or_log(&store, &config, &state.opts.discovery);
        Ok((report, found))
    });
    let mut job = state.job();
    job.running = false;
    job.error = None;
    match result {
        Ok((report, found)) => {
            for unread in &report.unread {
                eprintln!("Grace couldn't read {unread}");
            }
            job.last = Some(report);
            // Without this scan's findings, the last one's would read as its.
            job.found = None;
            match found {
                Ok(found) => job.found = Some(found),
                Err(err) => job.error = Some(format!("couldn't look for broken rules: {err:#}")),
            }
        }
        Err(err) => job.error = Some(format!("{err:#}")),
    }
    if let Some(error) = &job.error {
        eprintln!("Grace couldn't check your sessions: {error}");
    }
}

#[derive(Debug, Deserialize)]
struct SessionsParams {
    q: Option<String>,
    project: Option<String>,
    limit: Option<u32>,
}

async fn list_sessions(
    State(state): State<Shared>,
    Query(params): Query<SessionsParams>,
) -> ApiResult<Vec<crate::store::SessionRow>> {
    let db = state.db_path();
    let rows = blocking(move || {
        Store::open(&db)?.list_sessions(&SessionQuery {
            q: params.q,
            project: params.project,
            limit: params.limit.unwrap_or(200).min(1_000),
            ..SessionQuery::default()
        })
    })
    .await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize)]
struct DetailParams {
    after: Option<u64>,
    /// Start at this transcript line, for a link from a finding.
    from_line: Option<u64>,
    limit: Option<u32>,
}

async fn session_detail(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Query(params): Query<DetailParams>,
) -> ApiResult<crate::store::SessionDetail> {
    let db = state.db_path();
    let detail = blocking(move || {
        let store = Store::open(&db)?;
        let after = match (params.after, params.from_line) {
            (None, Some(line)) => store.last_event_before_line(id, line)?,
            (after, _) => after,
        };
        store.session_detail(id, after, params.limit.unwrap_or(200))
    })
    .await?;
    detail.map(Json).ok_or(ApiError::NotFound)
}

const UI_MISSING: &str = "<!doctype html><title>Grace</title><p>Grace's web UI isn't built yet. \
     Run <code>pnpm -C ui build</code>, then restart <code>grace serve</code>.</p>";

async fn ui_file(State(state): State<Shared>, request: Request) -> Response {
    let path = request.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let Some(ui) = &state.opts.ui else {
        return plain(StatusCode::NOT_FOUND, "Not found.");
    };
    match ui(path) {
        Some(file) => served(path, file),
        None if path == "index.html" => (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            UI_MISSING,
        )
            .into_response(),
        None => plain(StatusCode::NOT_FOUND, "Not found."),
    }
}

fn served(path: &str, file: UiFile) -> Response {
    let cache = if path == "index.html" {
        "no-cache"
    } else {
        "public, max-age=31536000, immutable"
    };
    let headers = [
        (header::CONTENT_TYPE, file.mime),
        (header::CACHE_CONTROL, cache),
    ];
    let mut response = (headers, file.bytes).into_response();
    if file.gzip {
        let gzip = header::HeaderValue::from_static("gzip");
        response
            .headers_mut()
            .insert(header::CONTENT_ENCODING, gzip);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_which_pages_are_gzipped() {
        let encoding = |gzip| {
            let file = UiFile {
                bytes: Cow::Borrowed(b"x"),
                mime: "text/css",
                gzip,
            };
            let response = served("assets/app.css", file);
            response.headers().get(header::CONTENT_ENCODING).cloned()
        };
        assert_eq!(encoding(true).unwrap(), "gzip");
        assert_eq!(encoding(false), None);
    }

    #[test]
    fn local_hosts_only() {
        for host in [
            "127.0.0.1:4000",
            "localhost:4000",
            "[::1]:4000",
            "127.0.0.1",
        ] {
            assert!(is_local_host(host), "{host}");
        }
        for host in [
            "evil.example",
            "evil.example:4000",
            "127.0.0.1.evil.example:80",
            "",
        ] {
            assert!(!is_local_host(host), "{host}");
        }
    }

    #[test]
    fn tokens_are_long_and_random() {
        let (a, b) = (random_token(), random_token());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
    }

    #[test]
    fn token_check() {
        let mut headers = HeaderMap::new();
        assert!(!token_matches(&headers, "abc"));
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer abc"),
        );
        assert!(token_matches(&headers, "abc"));
        assert!(!token_matches(&headers, "abd"));
        assert!(!token_matches(&headers, "abcd"));
    }

    #[test]
    fn a_new_scan_keeps_what_the_last_one_said_until_it_ends() {
        let mut job = ScanJob {
            done: 3,
            total: 3,
            last: Some(ScanReport::default()),
            error: Some("disk I/O error".into()),
            ..ScanJob::default()
        };
        job.start();
        assert!(job.running);
        assert_eq!((job.done, job.total), (0, 0));
        assert!(job.last.is_some());
        assert_eq!(job.error.as_deref(), Some("disk I/O error"));
    }
}
