//! The Quick check, connected: [`prepare`] picks the chat and the AI, and says
//! what asking would send and cost. [`ask`] runs the AI's own command
//! ([`Program`]), once, after a yes to exactly that, and the database keeps
//! how it went.
//!
//! The commands, and the sources for them, are in
//! `docs/plans/m7-memory-quick.md`. Each asks in a session of its own that
//! isn't saved, so the person's chat and files stay as they are. Grace never
//! reads the AI's login; its command does that itself.

use crate::config::Config;
use crate::discover::DiscoveryEnv;
use crate::fingerprint::fnv1a64;
use crate::keep::Keep;
use crate::quick_check::{self as quick, Asker, Outcome, Plan, QUESTIONS, Reply, Way};
use crate::store::{ProjectRow, SessionQuery, SessionRow, Store};
use crate::{ToolId, files, memory_check, process, timefmt};
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use toml_edit::DocumentMut;

/// How long an AI gets to answer.
const LIMIT: Duration = Duration::from_secs(3 * 60);
/// How much of a chat's end to read for its size.
const TAIL_BYTES: u64 = 8 * 1024 * 1024;
/// How many checks [`recent`] lists.
const RECENT: u32 = 20;

/// For another plan than the one the person said yes to.
pub const CHANGED: &str = "The chat or the rules changed after Grace showed the cost, so she asked nothing. Take another look first.";

/// What to ask. All of it can be left out: that's a copy of the project's
/// latest chat.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Wanted {
    pub ai: Option<ToolId>,
    /// Grace's number for the chat.
    pub session: Option<i64>,
    /// Ask in a new chat, to see whether the rules arrive at all.
    pub new_chat: bool,
}

/// The chat whose copy is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chat {
    pub id: i64,
    pub session_id: String,
    pub title: Option<String>,
}

/// Stops a check that's being asked, from another thread.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// A check that waits for a yes.
#[derive(Debug, Clone, Serialize)]
pub struct Ready {
    #[serde(flatten)]
    pub plan: Plan,
    /// `None` for a new chat.
    pub session: Option<Chat>,
    /// Stands for exactly this check. Handing it to [`ask`] is the yes.
    pub token: String,
    #[serde(skip)]
    program: Program,
}

impl Ready {
    /// Stops it once it's asked.
    pub fn stop(&self) -> Stop {
        self.program.stop.clone()
    }
}

/// A chat that was compacted, and not checked since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub ai: ToolId,
    pub session: Chat,
    pub compacted_at: String,
}

/// A check that was asked.
#[derive(Debug, Clone, Serialize)]
pub struct Done {
    pub ai: ToolId,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// How an earlier check went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Earlier {
    pub id: i64,
    pub ai: ToolId,
    /// `None` for a new chat.
    pub session_id: Option<String>,
    pub asked_at: String,
    pub asked: usize,
    pub knew: usize,
    pub missed: Vec<String>,
    /// False when the AI looked something up.
    pub counts: bool,
    pub tokens: Option<u64>,
}

// Before asking.

/// What a check would ask, where, and what it costs. Starts nothing.
pub fn prepare(
    store: &Store,
    env: &DiscoveryEnv,
    project: &ProjectRow,
    wanted: Wanted,
) -> Result<Ready> {
    let folder = Path::new(&project.path);
    let rules = match Keep::load(folder)? {
        Some(keep) => keep.rules()?,
        None => Vec::new(),
    };
    if rules.is_empty() {
        bail!("This project has no rules to ask about. Add one first.");
    }
    let config = Config::load(&env.grace_home)?;
    if let Some(ai) = wanted.ai {
        allowed(&config, ai)?;
    }
    let chat = chat(store, &config, project, &wanted)?;
    let ai = match (wanted.ai, &chat) {
        (Some(ai), _) => ai,
        (None, Some(chat)) => chat.tool,
        (None, None) => bail!(
            "Grace hasn't seen a chat with Claude Code or Codex in this project, so there's none to check. Ask in a new chat instead."
        ),
    };
    allowed(&config, ai)?;
    let chat = chat.filter(|_| !wanted.new_chat);
    if chat.is_none() && !wanted.new_chat {
        bail!(
            "Grace hasn't seen a chat with {} in this project. Ask in a new chat instead.",
            ai.display_name()
        );
    }
    let way = match &chat {
        Some(chat) => Way::CopyOfChat {
            chat_tokens: chat_tokens(ai, Path::new(&chat.source_file)),
        },
        None => Way::NewChat,
    };
    let plan = quick::plan(ai, &rules, &way, QUESTIONS)?;
    let id = chat.as_ref().map(|chat| chat.session_id.as_str());
    let program = program(env, ai, id, folder)?;
    let token = fnv1a64(
        format!(
            "{}\0{id:?}\0{}\0{}",
            ai.as_str(),
            plan.prompt,
            plan.cost.sentence
        )
        .as_bytes(),
    );
    Ok(Ready {
        plan,
        session: chat.map(|chat| Chat {
            id: chat.id,
            session_id: chat.session_id,
            title: chat.title,
        }),
        token,
        program,
    })
}

fn allowed(config: &Config, ai: ToolId) -> Result<()> {
    let name = ai.display_name();
    if !matches!(ai, ToolId::ClaudeCode | ToolId::Codex) {
        bail!("The Quick check works with Claude Code and Codex, not with {name}.");
    }
    if !config.tool_enabled(ai) {
        bail!("{name} is switched off in Grace. Turn it on in the app, under Connections.");
    }
    Ok(())
}

/// The chat the person named, or else the latest, with the AI they named.
fn chat(
    store: &Store,
    config: &Config,
    project: &ProjectRow,
    wanted: &Wanted,
) -> Result<Option<SessionRow>> {
    if let Some(id) = wanted.session.filter(|_| !wanted.new_chat) {
        let chat = store.session(id)?;
        let chat = chat.filter(|chat| chat.project_path.as_ref() == Some(&project.path));
        let chat = chat.ok_or_else(|| anyhow!("That chat isn't in this project."))?;
        if let Some(ai) = wanted.ai.filter(|ai| *ai != chat.tool) {
            bail!(
                "That chat is with {}, not with {}.",
                chat.tool.display_name(),
                ai.display_name()
            );
        }
        return Ok(Some(chat));
    }
    let mut latest: Option<SessionRow> = None;
    for tool in [ToolId::ClaudeCode, ToolId::Codex] {
        if wanted.ai.is_some_and(|ai| ai != tool) || !config.tool_enabled(tool) {
            continue;
        }
        let found = store.list_sessions(&SessionQuery {
            project: Some(project.path.clone()),
            tool: Some(tool),
            limit: 1,
            ..SessionQuery::default()
        })?;
        latest = latest
            .into_iter()
            .chain(found)
            .max_by(|a, b| a.last_active_at.cmp(&b.last_active_at));
    }
    Ok(latest)
}

/// How much of the chat the AI reads again: its last request and the answer
/// to it, or what a compaction since then left. `None` when it doesn't say.
fn chat_tokens(ai: ToolId, file: &Path) -> Option<usize> {
    let mut file = File::open(file).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))
        .ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let size = |value: &Value| value.as_u64().and_then(|size| usize::try_from(size).ok());
    // Most lines are long and say nothing about it.
    let marks: &[&str] = match ai {
        ToolId::Codex => &["token_count", "\"compacted\""],
        _ => &["\"usage\"", "compact_boundary"],
    };
    let lines = text.lines().rev();
    for line in lines.filter(|line| marks.iter().any(|mark| line.contains(mark))) {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let found = match ai {
            ToolId::Codex => {
                if entry["type"] == "compacted" {
                    return None;
                }
                let payload = &entry["payload"];
                (payload["type"] == "token_count")
                    .then(|| size(&payload["info"]["last_token_usage"]["total_tokens"]))
                    .flatten()
            }
            _ if entry["isSidechain"] == true => None,
            _ if entry["subtype"] == "compact_boundary" => {
                return size(&entry["compactMetadata"]["postTokens"]);
            }
            _ if entry["type"] == "assistant" => {
                usize::try_from(claude_total(&entry["message"]["usage"])).ok()
            }
            _ => None,
        };
        if let Some(found) = found.filter(|found| *found > 0) {
            return Some(found);
        }
    }
    None
}

/// What a request to Claude held, and the answer to it.
fn claude_total(usage: &Value) -> u64 {
    [
        "input_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
        "output_tokens",
    ]
    .iter()
    .filter_map(|name| usage[name].as_u64())
    .sum()
}

// Asking.

/// The projects where a check is being asked.
static ASKING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

struct Turn(String);

impl Turn {
    /// `None` while another check runs there, so pressing twice costs once.
    fn take(project: &str) -> Option<Turn> {
        let fresh = Turn::asking().insert(project.to_string());
        fresh.then(|| Turn(project.to_string()))
    }

    fn asking() -> MutexGuard<'static, BTreeSet<String>> {
        ASKING.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        Turn::asking().remove(&self.0);
    }
}

/// Asks, once, and remembers how it went. `agreed` is the token of the check
/// the person said yes to; for any other, nothing is asked.
pub fn ask(store: &Store, project: &ProjectRow, ready: &Ready, agreed: &str) -> Result<Done> {
    if agreed != ready.token {
        bail!(CHANGED);
    }
    let Some(_turn) = Turn::take(&project.path) else {
        bail!("A Quick check is already running in this project. Wait for that one.");
    };
    let asked_at = timefmt::now_rfc3339();
    let plan = &ready.plan;
    let outcome = quick::run(plan, &plan.cost, &mut ready.program.clone())?;
    let chat = ready.session.as_ref().map(|chat| &chat.session_id);
    let saved = store.conn().execute(
        "INSERT INTO quick_checks
             (project_path, session_id, ai, asked_at, asked, knew, missed, counts, tokens)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            project.path,
            chat,
            plan.ai.as_str(),
            asked_at,
            i64::try_from(outcome.answers.len())?,
            i64::try_from(outcome.right)?,
            serde_json::to_string(&outcome.missed)?,
            outcome.counts,
            outcome.tokens.and_then(|tokens| i64::try_from(tokens).ok()),
        ],
    );
    // The answer was paid for, so it's shown either way.
    if let Err(err) = saved {
        eprintln!("Grace couldn't save how a Quick check went: {err}");
    }
    Ok(Done {
        ai: plan.ai,
        outcome,
    })
}

/// The project's latest checks, newest first.
pub fn recent(store: &Store, project: &ProjectRow) -> Result<Vec<Earlier>> {
    let mut statement = store.conn().prepare(
        "SELECT id, ai, session_id, asked_at, asked, knew, missed, counts, tokens
         FROM quick_checks WHERE project_path = ?1 ORDER BY id DESC LIMIT ?2",
    )?;
    let mut rows = statement.query(params![project.path, RECENT])?;
    let mut checks = Vec::new();
    while let Some(row) = rows.next()? {
        let (ai, missed): (String, String) = (row.get(1)?, row.get(6)?);
        let (asked, knew): (i64, i64) = (row.get(4)?, row.get(5)?);
        checks.push(Earlier {
            id: row.get(0)?,
            ai: serde_json::from_value(Value::String(ai))?,
            session_id: row.get(2)?,
            asked_at: row.get(3)?,
            asked: usize::try_from(asked)?,
            knew: usize::try_from(knew)?,
            missed: serde_json::from_str(&missed)?,
            counts: row.get(7)?,
            tokens: row
                .get::<_, Option<i64>>(8)?
                .and_then(|tokens| u64::try_from(tokens).ok()),
        });
    }
    Ok(checks)
}

/// Whether the project's latest chat was compacted and not checked since:
/// the moment a check is worth its cost. Starts nothing.
pub fn offer(store: &Store, config: &Config, project: &ProjectRow) -> Result<Option<Offer>> {
    let Some(chat) = chat(store, config, project, &Wanted::default())? else {
        return Ok(None);
    };
    let compacted_at: Option<String> = store.conn().query_row(
        "SELECT max(ts) FROM boundaries WHERE session_ref = ?1 AND kind = 'compaction'",
        [chat.id],
        |row| row.get(0),
    )?;
    let Some(compacted_at) = compacted_at else {
        return Ok(None);
    };
    let checked_at: Option<String> = store.conn().query_row(
        "SELECT max(asked_at) FROM quick_checks WHERE project_path = ?1 AND session_id = ?2",
        params![project.path, chat.session_id],
        |row| row.get(0),
    )?;
    let at = |ts: &String| timefmt::parse_rfc3339_ms(ts);
    if checked_at.as_ref().and_then(at) >= at(&compacted_at) {
        return Ok(None);
    }
    Ok(Some(Offer {
        ai: chat.tool,
        session: Chat {
            id: chat.id,
            session_id: chat.session_id,
            title: chat.title,
        },
        compacted_at,
    }))
}

// The AIs' own commands.

/// An AI's command, which asks in a session of its own.
#[derive(Debug, Clone)]
pub struct Program {
    ai: ToolId,
    path: PathBuf,
    args: Vec<String>,
    folder: PathBuf,
    /// The person's own folder of settings for it.
    own: PathBuf,
    /// How long it gets to answer. Then it's stopped.
    pub limit: Duration,
    pub stop: Stop,
}

/// The command that asks `ai` in `folder`: in a copy of the chat `session`,
/// or in a new one.
pub fn program(
    env: &DiscoveryEnv,
    ai: ToolId,
    session: Option<&str>,
    folder: &Path,
) -> Result<Program> {
    let name = match ai {
        ToolId::Codex => "codex",
        _ => "claude",
    };
    if !folder.is_dir() {
        bail!("{} isn't on this computer any more.", folder.display());
    }
    let own = match ai {
        ToolId::Codex => &env.codex_home,
        _ => &env.claude_home,
    };
    check_settings(ai, folder, own)?;
    let path = env.find_executable(name).ok_or_else(|| {
        let app = ai.display_name();
        anyhow!(
            "Grace couldn't find the `{name}` command on this computer. The Quick check needs it, even if you use {app} in its app. Install {app} for the terminal, then try again."
        )
    })?;
    let mut args: Vec<&str> = Vec::new();
    let folder_name = folder.to_string_lossy();
    if ai == ToolId::Codex {
        args.extend(["exec", "--ephemeral", "--sandbox", "read-only", "--json"]);
        args.extend(["--skip-git-repo-check", "-C", &folder_name]);
        args.extend(["-c", "features.hooks=false"]);
        if let Some(session) = session {
            args.extend(["fork", session]);
        }
        args.push("-");
    } else {
        args.push("-p");
        if let Some(session) = session {
            args.extend(["--resume", session, "--fork-session"]);
        }
        args.extend(["--no-session-persistence", "--tools", ""]);
        args.extend(["--disallowedTools", "mcp__*", "--strict-mcp-config"]);
        args.extend(["--max-turns", "1"]);
        args.extend(["--settings", r#"{"disableAllHooks":true}"#]);
        args.extend(["--output-format", "json"]);
    }
    Ok(Program {
        ai,
        path,
        args: args.into_iter().map(String::from).collect(),
        folder: folder.to_path_buf(),
        own: own.clone(),
        limit: LIMIT,
        stop: Stop::default(),
    })
}

/// What a project may set for Claude Code without the Quick check minding. It
/// can't send the person's login anywhere or start a program: the check turns
/// hooks, tools and MCP servers off.
const HARMLESS_IN_CLAUDE_CODE: [&str; 21] = [
    "$schema",
    "alwaysThinkingEnabled",
    "attribution",
    "autoMemoryDirectory",
    "autoMemoryEnabled",
    "cleanupPeriodDays",
    "companyAnnouncements",
    "disableAllHooks",
    "disabledMcpjsonServers",
    "effortLevel",
    "enableAllProjectMcpServers",
    "enabledMcpjsonServers",
    "hooks",
    "includeCoAuthoredBy",
    "language",
    "model",
    "outputStyle",
    "permissions",
    "plansDirectory",
    "respectGitignore",
    "spinnerTipsEnabled",
];
/// The same for Codex, which gets no hooks either.
const HARMLESS_IN_CODEX: [&str; 17] = [
    "approval_policy",
    "file_opener",
    "hide_agent_reasoning",
    "history",
    "hooks",
    "model",
    "model_reasoning_effort",
    "model_reasoning_summary",
    "model_verbosity",
    "personality",
    "project_doc_fallback_filenames",
    "project_doc_max_bytes",
    "project_root_markers",
    "sandbox_mode",
    "sandbox_workspace_write",
    "show_raw_agent_reasoning",
    "web_search",
];

/// Refuses when the project's own settings for the AI could send the person's
/// login to another address, or start a program. Claude Code's command applies
/// them without a question, and Codex's in a project that's trusted, so Grace
/// lets through only what she knows.
/// `own` has the person's own settings, which are theirs to choose.
fn check_settings(ai: ToolId, folder: &Path, own: &Path) -> Result<()> {
    let (names, harmless): (&[&str], &[&str]) = match ai {
        ToolId::Codex => (&[".codex/config.toml"], &HARMLESS_IN_CODEX),
        _ => (
            &[".claude/settings.json", ".claude/settings.local.json"],
            &HARMLESS_IN_CLAUDE_CODE,
        ),
    };
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let (folder, own) = (real(folder), real(own));
    let top = files::repository(&folder);
    let mut folders: Vec<&Path> = folder
        .ancestors()
        .take_while(|above| above.starts_with(top))
        .collect();
    // A worktree shares some settings with the repository it belongs to.
    let main = memory_check::repository(&folder);
    folders.push(&main);
    let app = ai.display_name();
    let files = folders
        .iter()
        .flat_map(|folder| names.iter().map(|name| (*name, folder.join(name))));
    for (name, path) in files {
        if path.parent().map(real).as_ref() == Some(&own) {
            continue;
        }
        let keys = files::text(&path).ok().and_then(|text| match text {
            None => Some(Vec::new()),
            Some(text) if ai == ToolId::Codex => {
                let set = text.parse::<DocumentMut>().ok()?;
                Some(set.iter().map(|(key, _)| key.to_string()).collect())
            }
            Some(text) if text.trim().is_empty() => Some(Vec::new()),
            Some(text) => {
                let set: Map<String, Value> = serde_json::from_str(&text).ok()?;
                Some(set.keys().cloned().collect())
            }
        });
        let Some(keys) = keys else {
            bail!(
                "Grace couldn't read {name}, this project's own settings for {app}, so she asked nothing. Fix that file, then try again."
            );
        };
        if let Some(key) = keys.iter().find(|key| !harmless.contains(&key.as_str())) {
            bail!(
                "This project sets `{key}` for {app}, in {name}. That could send your login somewhere else or start a program, so Grace asked nothing. Take it out of that file to use the Quick check here."
            );
        }
    }
    Ok(())
}

impl Asker for Program {
    fn ask(&mut self, prompt: &str) -> Result<Reply> {
        // They can have changed since the person looked.
        check_settings(self.ai, &self.folder, &self.own)?;
        let mut child = process::command(&self.path)
            .args(&self.args)
            .current_dir(&self.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("couldn't start {}", self.path.display()))?;
        let stdout = child.stdout.take().map(Listener::new);
        let stderr = child.stderr.take().map(Listener::new);
        if let Some(mut stdin) = child.stdin.take() {
            // One that stopped already says why itself.
            let _ = stdin.write_all(prompt.as_bytes());
        }
        let Some(status) = wait(&mut child, self.limit, &self.stop)? else {
            if self.stop.stopped() {
                bail!("you stopped it");
            }
            bail!(
                "it took too long, so Grace stopped it after {} seconds",
                self.limit.as_secs()
            );
        };
        let heard = |one: Option<Listener>| one.map(Listener::heard).unwrap_or_default();
        let (said, errors) = (heard(stdout), heard(stderr));
        let reply = match self.ai {
            ToolId::Codex => codex_reply(&said),
            _ => claude_reply(&said),
        };
        reply.and_then(|reply| match reply {
            Some(reply) if status.success() => Ok(reply),
            _ => Err(went_wrong(status, &errors)),
        })
    }
}

/// Collects what a program prints, as it comes: something it started can keep
/// its output open after it stopped.
struct Listener {
    heard: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
}

impl Listener {
    fn new(mut from: impl Read + Send + 'static) -> Listener {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let into = heard.clone();
        let reader = std::thread::spawn(move || {
            let mut part = [0; 8 * 1024];
            while let Ok(read @ 1..) = from.read(&mut part) {
                let mut into = into.lock().unwrap_or_else(PoisonError::into_inner);
                into.extend_from_slice(&part[..read]);
            }
        });
        Listener { heard, reader }
    }

    fn heard(self) -> String {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !self.reader.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&heard).into_owned()
    }
}

/// Waits until the program is done. `None` when it was stopped: by the person,
/// or because it took longer than `limit`.
fn wait(child: &mut Child, limit: Duration, stopped: &Stop) -> Result<Option<ExitStatus>> {
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) if Instant::now() < deadline && !stopped.stopped() => {
                std::thread::sleep(Duration::from_millis(50));
            }
            late => {
                stop(child);
                late.context("couldn't wait for it")?;
                return Ok(None);
            }
        }
    }
}

/// Stops the program and what it started, which would go on spending tokens.
/// Codex's command, for one, starts another program that does the work, and
/// passes a polite request to stop on to it.
fn stop(child: &mut Child) {
    let id = child.id().to_string();
    let mut asking = if cfg!(windows) {
        let mut asking = process::command("taskkill");
        asking.args(["/T", "/F", "/PID", &id]);
        asking
    } else {
        let mut asking = process::command("/bin/kill");
        asking.args(["-TERM", &id]);
        asking
    };
    let quiet = asking.stdin(Stdio::null()).stdout(Stdio::null());
    if quiet.stderr(Stdio::null()).status().is_ok() {
        let deadline = Instant::now() + Duration::from_secs(2);
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Why there's no answer, as far as the program said.
fn went_wrong(status: ExitStatus, errors: &str) -> anyhow::Error {
    let last = errors.lines().rev().find(|line| !line.trim().is_empty());
    match last {
        Some(last) => anyhow!("it said “{}”", last.trim()),
        None => anyhow!("it said nothing ({status})"),
    }
}

/// Claude Code's `--output-format json`: one result, or a list that ends with
/// one. `None` when there's none.
fn claude_reply(said: &str) -> Result<Option<Reply>> {
    let Ok(said) = serde_json::from_str::<Value>(said.trim()) else {
        return Ok(None);
    };
    let result = match &said {
        Value::Array(list) => list.iter().rfind(|one| one["type"] == "result"),
        one => Some(one),
    };
    let Some(result) = result else {
        return Ok(None);
    };
    let text = result["result"].as_str();
    if result["is_error"] == true || text.is_none() {
        let why = text.or(result["subtype"].as_str());
        bail!("it said “{}”", why.unwrap_or("an error"));
    }
    let tokens = claude_total(&result["usage"]);
    Ok(Some(Reply {
        text: text.unwrap_or_default().to_string(),
        // It has no tools to look anything up with.
        looked_up: false,
        tokens: (tokens > 0).then_some(tokens),
    }))
}

/// What Codex can do in a turn without looking anything up. Anything else
/// counts as looking: a kind Grace doesn't know could be.
const CODEX_ONLY_TALKS: &[&str] = &[
    "agent_message",
    "reasoning",
    "error",
    "todo_list",
    "hook_prompt",
];

/// The events of Codex's `--json`, one on each line. `None` when there's no
/// answer among them.
fn codex_reply(said: &str) -> Result<Option<Reply>> {
    let (mut text, mut looked_up, mut tokens) = (None, false, None);
    let mut trouble: Option<String> = None;
    for line in said.lines() {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let item = &event["item"];
        match event["type"].as_str().unwrap_or_default() {
            kind if kind.starts_with("item.") => {
                let what = item["type"].as_str().unwrap_or_default();
                looked_up |= !CODEX_ONLY_TALKS.contains(&what);
                if what == "agent_message" && kind == "item.completed" {
                    text = item["text"].as_str().map(String::from);
                }
            }
            "turn.completed" => {
                let usage = &event["usage"];
                // The cached and the reasoning ones are among these.
                let parts = [&usage["input_tokens"], &usage["output_tokens"]];
                let sum: u64 = parts.iter().filter_map(|part| part.as_u64()).sum();
                tokens = (sum > 0).then_some(sum);
            }
            "turn.failed" => trouble = event["error"]["message"].as_str().map(String::from),
            "error" => trouble = event["message"].as_str().map(String::from),
            _ => {}
        }
    }
    match (text, tokens, trouble) {
        // An error that it got over, such as a lost connection, is no matter.
        (None, _, Some(trouble)) | (_, None, Some(trouble)) => bail!("it said “{trouble}”"),
        (text, ..) => Ok(text.map(|text| Reply {
            text,
            looked_up,
            tokens,
        })),
    }
}
