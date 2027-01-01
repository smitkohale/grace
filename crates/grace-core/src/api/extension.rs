//! What the browser extension talks to (spec §8.7): a listener of its own on
//! a fixed address, with only the extension's requests. `docs/plans/
//! m6-extension.md` has the contract. Also the main API behind "Browser
//! extension" on Connections.
//!
//! A web page can send requests here too. So each has to name this address
//! exactly, come from the paired extension, and carry its token.

use super::{ApiError, ApiResult, Shared, blocking_api, random_token};
use crate::browsers::{self, Browser, Code, Pairing};
use crate::config::Config;
use crate::pack::{self, Target};
use crate::store::{ProjectRow, Store};
use crate::timefmt::now_ms;
use crate::{Redactor, web_chats};
use anyhow::{Context, anyhow};
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, Method, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::path::Path as FsPath;
use std::sync::{Mutex, MutexGuard, PoisonError};

const API: &str = "/api/extension/v1";
const MOST_PAIRING: usize = 1024;
const MOST_CHAT: usize = 10 * 1024 * 1024;
/// A chat that's too big is still read up to here, or the browser would see a
/// broken connection in place of why.
const MOST_READ: usize = 64 * 1024 * 1024;

/// The listener and the code that's showing.
pub(super) struct Extension {
    address: SocketAddr,
    now: Mutex<Listening>,
    pairing: Mutex<Pairing>,
}

#[derive(Default)]
struct Listening {
    on: bool,
    /// Why it isn't, when it should be.
    trouble: Option<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Extension {
    pub(super) fn new(address: SocketAddr) -> Extension {
        Extension {
            address,
            now: Mutex::default(),
            pairing: Mutex::default(),
        }
    }
}

/// Listens from now until Grace quits, unless she does already.
fn listen(state: &Shared) -> anyhow::Result<()> {
    let mut now = lock(&state.extension.now);
    if now.on {
        return Ok(());
    }
    let started = open(state);
    now.on = started.is_ok();
    now.trouble = started.as_ref().err().map(|err| format!("{err:#}"));
    started
}

fn open(state: &Shared) -> anyhow::Result<()> {
    let address = state.extension.address;
    let listener = std::net::TcpListener::bind(address).map_err(|err| match err.kind() {
        ErrorKind::AddrInUse => {
            anyhow!("Another program is using {address}, where the browser extension looks for me.")
        }
        _ => anyhow!("I can't listen on {address} for the browser extension: {err}"),
    })?;
    listener.set_nonblocking(true)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let router = Router::new().fallback(answer).with_state(state.clone());
    let serve = move || {
        let served = runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener)?;
            axum::serve(listener, router).await
        });
        if let Err(err) = served {
            eprintln!("Grace stopped listening for the browser extension: {err}");
        }
    };
    std::thread::Builder::new()
        .name("browser extension".into())
        .spawn(serve)
        .context("couldn't start listening for the browser extension")?;
    Ok(())
}

/// Listens when a browser is paired. Otherwise there's nobody to listen for.
pub(super) fn start(state: &Shared) -> anyhow::Result<()> {
    // Without a database no browser is paired, and none should be made here.
    let db = state.db_path();
    if !db.exists() || browsers::list(&Store::open(&db)?)?.is_empty() {
        return Ok(());
    }
    listen(state)
}

// ----- what the extension asks -----

/// A request that isn't done, and why.
struct Refusal(StatusCode, String);

impl<E: Into<anyhow::Error>> From<E> for Refusal {
    fn from(err: E) -> Refusal {
        // It can name files, which the extension has no need for.
        let err: anyhow::Error = err.into();
        eprintln!("Grace couldn't answer the browser extension: {err:#}");
        let why = "Something went wrong in Grace.";
        Refusal(StatusCode::INTERNAL_SERVER_ERROR, why.into())
    }
}

fn refuse(status: StatusCode, why: &str) -> Refusal {
    Refusal(status, why.into())
}

fn not_found() -> Refusal {
    refuse(StatusCode::NOT_FOUND, "Not found.")
}

type Answer = Result<(StatusCode, Value), Refusal>;

async fn answer(State(state): State<Shared>, request: Request<Body>) -> Response {
    let answer = answer_to(state, request).await;
    let (status, body) = answer.unwrap_or_else(|Refusal(status, why)| {
        let body = json!({ "error": why });
        (status, body)
    });
    let no_store = [(header::CACHE_CONTROL, "no-store")];
    match status {
        StatusCode::NO_CONTENT => (status, no_store).into_response(),
        _ => (status, no_store, Json(body)).into_response(),
    }
}

/// The header's value. `Err` when it's there twice, or isn't text.
fn one(headers: &HeaderMap, name: HeaderName) -> Result<Option<&str>, ()> {
    let mut all = headers.get_all(name).iter();
    match (all.next(), all.next()) {
        (None, _) => Ok(None),
        (Some(value), None) => value.to_str().map(Some).map_err(|_| ()),
        (Some(_), Some(_)) => Err(()),
    }
}

fn is_extension(origin: &str) -> bool {
    origin
        .strip_prefix("chrome-extension://")
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| matches!(b, b'a'..=b'p')))
}

async fn answer_to(state: Shared, request: Request<Body>) -> Answer {
    let (head, body) = request.into_parts();
    let own = state.extension.address.to_string();
    // A page whose own name leads to this computer still sends that name.
    if one(&head.headers, header::HOST) != Ok(Some(own.as_str())) || head.uri.authority().is_some()
    {
        return Err(refuse(
            StatusCode::FORBIDDEN,
            "Grace only answers requests sent to 127.0.0.1.",
        ));
    }
    let wrong_page = || {
        refuse(
            StatusCode::FORBIDDEN,
            "This page isn't allowed to talk to Grace.",
        )
    };
    let origin = one(&head.headers, header::ORIGIN).map_err(|()| wrong_page())?;
    // Chromium sends no Origin with an extension's GET, but does with the rest.
    if origin.map_or(
        head.method != Method::GET && head.method != Method::OPTIONS,
        |origin| !is_extension(origin),
    ) {
        return Err(wrong_page());
    }
    let route = head.uri.path().strip_prefix(API).unwrap_or_default();
    if !route.starts_with('/') {
        return Err(not_found());
    }

    if (&head.method, route) == (&Method::POST, "/pair") {
        let origin = origin.ok_or_else(wrong_page)?.to_string();
        let agent = head.headers.get(header::USER_AGENT);
        let agent = agent.and_then(|agent| agent.to_str().ok());
        let agent = agent.unwrap_or_default().to_string();
        let body = to_bytes(body, MOST_PAIRING).await.unwrap_or_default();
        return off_thread(move || pair(&state, &origin, &agent, &body)).await;
    }

    // Who it is comes before reading what they send.
    let token = one(&head.headers, header::AUTHORIZATION).unwrap_or_default();
    let token = token.and_then(|value| value.strip_prefix("Bearer "));
    let token = token.unwrap_or_default().to_string();
    let asker = state.clone();
    let browser = off_thread(move || {
        let store = Store::open(&asker.db_path())?;
        Ok(browsers::with_token(&store, &token)?)
    })
    .await?
    .ok_or_else(|| {
        refuse(
            StatusCode::UNAUTHORIZED,
            "This browser isn't paired with Grace.",
        )
    })?;
    if origin.is_some_and(|origin| origin != browser.origin) {
        return Err(refuse(
            StatusCode::FORBIDDEN,
            "This extension isn't the one that was paired.",
        ));
    }

    let too_big = || {
        refuse(
            StatusCode::PAYLOAD_TOO_LARGE,
            "That chat is too big for Grace.",
        )
    };
    let body = to_bytes(body, MOST_READ).await.map_err(|_| too_big())?;
    if body.len() > MOST_CHAT {
        return Err(too_big());
    }
    let (method, route) = (head.method.clone(), route.to_string());
    off_thread(move || route_to(&state, &browser, &method, &route, &body)).await
}

async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    tokio::task::spawn_blocking(work).await?
}

#[derive(Deserialize)]
struct PairRequest {
    code: String,
}

fn pair(state: &Shared, origin: &str, agent: &str, body: &Bytes) -> Answer {
    let given = serde_json::from_slice::<PairRequest>(body).map_or(String::new(), |ask| ask.code);
    if !lock(&state.extension.pairing).take(&given, now_ms()) {
        return Err(refuse(
            StatusCode::BAD_REQUEST,
            "That code is wrong or has expired.",
        ));
    }
    let token = random_token();
    browsers::add(&Store::open(&state.db_path())?, agent, origin, &token)?;
    Ok((StatusCode::OK, json!({ "token": token })))
}

fn route_to(
    state: &Shared,
    browser: &Browser,
    method: &Method,
    route: &str,
    body: &Bytes,
) -> Answer {
    let store = Store::open(&state.db_path())?;
    match (method.as_str(), route) {
        ("DELETE", "/pair") => {
            browsers::remove(&store, browser.id)?;
            Ok((StatusCode::NO_CONTENT, Value::Null))
        }
        ("GET", "/projects") => {
            let projects = store.list_projects()?.into_iter();
            let projects = projects.filter(|project| FsPath::new(&project.path).is_dir());
            let projects: Vec<Value> = projects
                .map(|project| json!({ "id": project.id, "name": project.name }))
                .collect();
            Ok((StatusCode::OK, json!({ "projects": projects })))
        }
        ("POST", "/packs") => make_pack(&store, body),
        ("POST", "/chats") => save_chat(state, store, body),
        ("DELETE", _) => match route.strip_prefix("/chats/") {
            Some(name) => undo_chat(state, store, name),
            None => Err(not_found()),
        },
        _ => Err(not_found()),
    }
}

fn project(store: &Store, id: i64) -> Result<ProjectRow, Refusal> {
    let project = store.project(id)?;
    project
        .filter(|project| FsPath::new(&project.path).is_dir())
        .ok_or_else(not_found)
}

#[derive(Deserialize)]
struct PackRequest {
    project_id: i64,
    #[serde(rename = "for")]
    target: Target,
}

fn make_pack(store: &Store, body: &Bytes) -> Answer {
    let wanted = serde_json::from_slice::<PackRequest>(body)
        .ok()
        .filter(|wanted| wanted.target != Target::Generic)
        .ok_or_else(|| {
            refuse(
                StatusCode::BAD_REQUEST,
                "Say which project, and for which AI.",
            )
        })?;
    let project = project(store, wanted.project_id)?;
    let pack = pack::for_project(store, &project, wanted.target, None, now_ms())?;
    Ok((StatusCode::OK, json!({ "text": pack.text })))
}

fn save_chat(state: &Shared, mut store: Store, body: &Bytes) -> Answer {
    let sent = serde_json::from_slice::<web_chats::Sent>(body)
        .ok()
        .filter(web_chats::Sent::fits)
        .ok_or_else(|| refuse(StatusCode::BAD_REQUEST, "That isn't a chat."))?;
    let project = sent.project_id.map(|id| project(&store, id)).transpose()?;
    let home = &state.opts.grace_home;
    let redactor = Redactor::new(Config::load(home)?.redact_emails);
    let mut name = random_token();
    name.truncate(32);
    let path = project.map(|project| project.path);
    web_chats::save(&mut store, home, &name, &sent, path, &redactor)?;
    Ok((StatusCode::CREATED, json!({ "id": name })))
}

fn undo_chat(state: &Shared, mut store: Store, name: &str) -> Answer {
    match web_chats::undo(&mut store, &state.opts.grace_home, name)? {
        true => Ok((StatusCode::NO_CONTENT, Value::Null)),
        false => Err(not_found()),
    }
}

// ----- "Browser extension" on Connections -----

#[derive(Debug, Serialize)]
pub(super) struct Now {
    address: String,
    listening: bool,
    /// Why she isn't listening though a browser is paired.
    trouble: Option<String>,
    /// The code to type in the extension, while it's good.
    code: Option<Code>,
    browsers: Vec<Browser>,
}

fn now(state: &Shared) -> Result<Now, ApiError> {
    let browsers = browsers::list(&Store::open(&state.db_path())?)?;
    if !browsers.is_empty() {
        // Tries again when she couldn't; what's wrong is in `trouble`.
        let _ = listen(state);
    }
    let code = lock(&state.extension.pairing).code(now_ms());
    let listening = lock(&state.extension.now);
    Ok(Now {
        address: format!("http://{}", state.extension.address),
        listening: listening.on,
        trouble: listening.trouble.clone(),
        code,
        browsers,
    })
}

pub(super) async fn get(State(state): State<Shared>) -> ApiResult<Now> {
    blocking_api(move || now(&state).map(Json)).await
}

pub(super) async fn show_code(State(state): State<Shared>) -> ApiResult<Now> {
    blocking_api(move || {
        listen(&state).map_err(|err| ApiError::Conflict(format!("{err:#}")))?;
        lock(&state.extension.pairing).show(random_number(), now_ms());
        now(&state).map(Json)
    })
    .await
}

pub(super) async fn hide_code(State(state): State<Shared>) -> ApiResult<Now> {
    blocking_api(move || {
        lock(&state.extension.pairing).hide();
        now(&state).map(Json)
    })
    .await
}

pub(super) async fn unpair(State(state): State<Shared>, Path(id): Path<i64>) -> ApiResult<Now> {
    blocking_api(
        move || match browsers::remove(&Store::open(&state.db_path())?, id)? {
            true => now(&state).map(Json),
            false => Err(ApiError::NotFound),
        },
    )
    .await
}

/// From the system, and below the largest multiple of a million, so every
/// code is as likely as any other.
fn random_number() -> u32 {
    loop {
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes).expect("the operating system's random number generator works");
        let number = u32::from_le_bytes(bytes);
        if number < 4_294_000_000 {
            return number;
        }
    }
}
