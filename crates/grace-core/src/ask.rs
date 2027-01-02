//! Letting an AI ask Grace (spec §8.5): her entry among the servers that
//! Claude Code and Codex start, which runs `grace mcp`. Off until the person
//! turns it on, for each AI by itself.
//!
//! Claude Code's file holds the person's account too, and Claude Code writes
//! it every few seconds. So Grace takes the lock that Claude Code itself uses,
//! changes only her entry in what's there at that moment, and keeps the copy
//! from before beside Claude Code's own, not in her folder. Codex's file can
//! hold keys as well, so its copy stays in Codex's folder. Antigravity's list of
//! servers can hold keys of other servers, so there Grace keeps no copy at all,
//! and changes her own entry in the text itself.

use crate::changes::{self, Change};
use crate::connect::PlannedChange;
use crate::discover::DiscoveryEnv;
use crate::fixes::{AppliedSwitch, SwitchPlan};
use crate::hooks::Hooks;
use crate::hooks_file::{self, Style, read_text};
use crate::store::Store;
use crate::{ToolId, antigravity_settings, json_text, sidecar};
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, TableLike, value};

/// What the AIs call Grace.
const NAME: &str = "grace";
const JSON_KEY: &str = "mcpServers";
const TOML_KEY: &str = "mcp_servers";
const JSON_FILE: &str = ".claude.json";
const TOML_FILE: &str = "config.toml";
/// Antigravity's, which can hold other servers' keys.
const SERVERS_FILE: &str = "mcp_config.json";
/// How old a lock is when whoever took it must be gone.
const STALE: Duration = Duration::from_secs(10);
const PATIENCE: Duration = Duration::from_secs(5);

/// Grace's entry: how the AI starts her.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    command: String,
    args: Vec<String>,
    /// What Codex doesn't pass on by itself, when it isn't the usual.
    env: BTreeMap<String, String>,
}

impl Entry {
    fn new(env: &DiscoveryEnv, ai: ToolId) -> Entry {
        let mut set = BTreeMap::new();
        if ai == ToolId::Codex {
            for (name, folder, usual) in [
                ("GRACE_HOME", &env.grace_home, ".grace"),
                ("CODEX_HOME", &env.codex_home, ".codex"),
            ] {
                if *folder != env.home.join(usual) {
                    set.insert(name.to_string(), folder.display().to_string());
                }
            }
        }
        Entry {
            command: sidecar::installed_cli(&env.grace_home)
                .display()
                .to_string(),
            args: vec!["mcp".into(), command_name(ai).into()],
            env: set,
        }
    }

    /// Whether it starts Grace, whichever copy of her program.
    fn is_graces(&self) -> bool {
        let args: Vec<&str> = self.args.iter().map(String::as_str).collect();
        matches!(args[..], ["mcp", "claude-code" | "codex" | "antigravity"])
    }
}

/// What Grace answers for: `grace mcp claude-code` or `grace mcp codex`.
fn command_name(ai: ToolId) -> &'static str {
    match ai {
        ToolId::Codex => "codex",
        ToolId::Antigravity => "antigravity",
        _ => "claude-code",
    }
}

/// The AI's settings file that lists its servers.
pub fn settings_path(env: &DiscoveryEnv, ai: ToolId) -> PathBuf {
    match ai {
        ToolId::Codex => env.codex_home.join(TOML_FILE),
        ToolId::Antigravity => env.gemini_home.join("config").join(SERVERS_FILE),
        // Beside `.claude`, unless the person moved that folder.
        _ if env.claude_home == env.home.join(".claude") => env.home.join(JSON_FILE),
        _ => env.claude_home.join(JSON_FILE),
    }
}

/// Whether `ai` can ask Grace.
pub fn is_on(env: &DiscoveryEnv, ai: ToolId) -> Result<bool> {
    let text = read_text(&settings_path(env, ai))?;
    Ok(match ai {
        ToolId::Codex => toml_entry(&toml(text.as_deref())?)
            .is_some_and(|(entry, enabled)| enabled && entry.is_graces()),
        _ => json_entry(&json_root(ai, text.as_deref())?).is_some_and(|entry| entry.is_graces()),
    })
}

/// What letting `ai` ask Grace, or no longer, would change. The preview has
/// only Grace's own entry: the rest of the file can hold what's private.
pub fn plan(env: &DiscoveryEnv, hooks: &Hooks, ai: ToolId, on: bool) -> Result<SwitchPlan> {
    if on {
        hooks.ready()?;
    }
    let path = settings_path(env, ai);
    let entry = Entry::new(env, ai);
    let current = read_text(&path)?;
    let changed = with_entry(ai, current.as_deref(), on.then_some(&entry))?.is_some();
    let app = ai.display_name();
    let file = file_name(&path);
    let change = PlannedChange {
        file: file.clone(),
        path: path.display().to_string(),
        summary: change_summary(ai, on),
        before: current.map(|_| String::new()),
        after: match on {
            true => with_entry(ai, None, Some(&entry))?.unwrap_or_default(),
            false => {
                format!("Grace's entry goes. Everything else in {file} stays as it is.\n")
            }
        },
        optional: false,
        structural: None,
    };
    Ok(SwitchPlan {
        on,
        summary: match on {
            true => {
                let untried = match ai {
                    ToolId::Antigravity => format!(" {}", antigravity_settings::UNTRIED),
                    _ => String::new(),
                };
                format!(
                    "Let {app} look up your rules and where you left off, and save a decision, a task or a broken rule.{untried}"
                )
            }
            false => format!("Stop letting {app} look things up in Grace."),
        },
        changes: changed.then_some(change).into_iter().collect(),
    })
}

/// Lets `ai` ask Grace, or no longer.
pub fn apply(
    store: &mut Store,
    env: &DiscoveryEnv,
    hooks: &Hooks,
    ai: ToolId,
    on: bool,
) -> Result<AppliedSwitch> {
    if plan(env, hooks, ai, on)?.changes.is_empty() {
        return Ok(AppliedSwitch {
            group_id: None,
            changes: Vec::new(),
        });
    }
    if on {
        hooks.install_program()?;
    }
    let change = change_entry(store, env, ai, on)?;
    Ok(AppliedSwitch {
        group_id: change.as_ref().and_then(|change| change.group_id),
        changes: change.into_iter().collect(),
    })
}

/// Whether Grace has an entry in `ai`'s settings, even one switched off there.
pub fn is_there(env: &DiscoveryEnv, ai: ToolId) -> Result<bool> {
    let text = read_text(&settings_path(env, ai))?;
    Ok(with_entry(ai, text.as_deref(), None)?.is_some())
}

/// Takes Grace's entry out of `ai`'s settings, as `grace hook remove --all`
/// does before Grace goes.
pub fn remove(store: &mut Store, env: &DiscoveryEnv, ai: ToolId) -> Result<Option<Change>> {
    change_entry(store, env, ai, false)
}

fn change_entry(
    store: &mut Store,
    env: &DiscoveryEnv,
    ai: ToolId,
    on: bool,
) -> Result<Option<Change>> {
    let path = settings_path(env, ai);
    let entry = Entry::new(env, ai);
    let _lock = Lock::on(&path)?;
    let current = read_text(&path)?;
    let Some(after) = with_entry(ai, current.as_deref(), on.then_some(&entry))? else {
        return Ok(None);
    };
    let before = match ai {
        // One that was switched off there let nobody ask, like none.
        ToolId::Codex => toml_entry(&toml(current.as_deref())?)
            .and_then(|(entry, enabled)| enabled.then_some(entry)),
        _ => json_entry(&json_root(ai, current.as_deref())?),
    };
    let app = ai.display_name();
    let what = match on {
        true => format!("Let {app} look things up in Grace"),
        false => format!("Stopped letting {app} look things up in Grace"),
    };
    let write = changes::Write {
        path: &path,
        contents: &after,
        summary: &change_summary(ai, on),
        group: Some(changes::begin_group(store, &what)?),
        structural: Some(match ai {
            ToolId::Antigravity => changes::Structural::AntigravityServer {
                before,
                listed: json_root(ai, current.as_deref())?.contains_key(JSON_KEY),
            },
            _ => changes::Structural::AskEntry { ai, before },
        }),
    };
    changes::write(store, &env.grace_home, &write)
}

fn change_summary(ai: ToolId, on: bool) -> String {
    let app = ai.display_name();
    match on {
        true => format!("Add Grace to {app}'s settings, so it can look things up there"),
        false => format!("Take Grace out of {app}'s settings, so it can't look things up there"),
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// The settings with this entry as Grace's, or without one; `None` when
/// they're so already.
pub(crate) fn with_entry(
    ai: ToolId,
    current: Option<&str>,
    entry: Option<&Entry>,
) -> Result<Option<String>> {
    match ai {
        ToolId::Codex => in_toml(current, entry),
        ToolId::Antigravity => in_antigravity(current, entry, true),
        _ => in_json(current, entry),
    }
}

fn someone_elses(app: ToolId) -> anyhow::Error {
    anyhow!(
        "{} already has another server called “grace”, so Grace changed nothing.",
        app.display_name()
    )
}

fn json_root(ai: ToolId, current: Option<&str>) -> Result<Map<String, Value>> {
    let (file, app) = match ai {
        ToolId::Antigravity => (SERVERS_FILE, ai.display_name()),
        _ => (JSON_FILE, "Claude Code"),
    };
    // These files have no hooks, so only their layout counts.
    let root = hooks_file::parse(current, file, app)?;
    match root.get(JSON_KEY) {
        None | Some(Value::Object(_)) => Ok(root),
        Some(_) => bail!("{file} isn't laid out the way {app} reads it, so Grace changed nothing."),
    }
}

/// Antigravity's servers with this entry as Grace's, or without one. Every
/// other byte of the file stays as it is. `listed` says whether it had a list
/// of servers before Grace's: one that she began goes with her.
pub(crate) fn in_antigravity(
    current: Option<&str>,
    entry: Option<&Entry>,
    listed: bool,
) -> Result<Option<String>> {
    let ai = ToolId::Antigravity;
    let root = json_root(ai, current)?;
    let text = current.filter(|text| !text.trim().is_empty());
    match (json_entry(&root), entry) {
        (None, None) => return Ok(None),
        (Some(there), None) if !there.is_graces() => return Ok(None),
        (Some(there), Some(_)) if !there.is_graces() => return Err(someone_elses(ai)),
        (Some(there), Some(entry)) if there == *entry => return Ok(None),
        _ => {}
    }
    let Some(entry) = entry else {
        let taken = text.and_then(|text| json_text::take(text, &[JSON_KEY], NAME));
        let alone = root[JSON_KEY].as_object().is_some_and(|all| all.len() == 1);
        return Ok(match taken {
            Some(taken) if alone && !listed => json_text::take(&taken, &[], JSON_KEY),
            taken => taken,
        });
    };
    let mut there = root.get(JSON_KEY).and_then(|all| all.get(NAME)).cloned();
    let value = there.get_or_insert_with(|| json!({}));
    value["command"] = json!(entry.command);
    value["args"] = json!(entry.args);
    value["env"] = json!(entry.env);
    Ok(json_text::put(
        text.unwrap_or("{}\n"),
        &[JSON_KEY],
        NAME,
        value,
    ))
}

/// Whether a file can hold keys of other programs, so that Grace never makes
/// a copy of it.
pub(crate) fn holds_others_keys(path: &Path) -> bool {
    path.file_name() == Some(SERVERS_FILE.as_ref())
}

/// What Claude Code has under Grace's name.
fn json_entry(root: &Map<String, Value>) -> Option<Entry> {
    let there = root.get(JSON_KEY)?.get(NAME)?;
    let args = there["args"].as_array().into_iter().flatten();
    let env = there["env"].as_object().into_iter().flatten();
    Some(Entry {
        command: there["command"].as_str().unwrap_or_default().into(),
        args: args.filter_map(Value::as_str).map(Into::into).collect(),
        env: env
            .filter_map(|(name, to)| Some((name.clone(), to.as_str()?.to_string())))
            .collect(),
    })
}

fn in_json(current: Option<&str>, entry: Option<&Entry>) -> Result<Option<String>> {
    let mut root = json_root(ToolId::ClaudeCode, current)?;
    match (json_entry(&root), entry) {
        (None, None) => return Ok(None),
        (Some(there), None) if !there.is_graces() => return Ok(None),
        (Some(there), Some(_)) if !there.is_graces() => {
            return Err(someone_elses(ToolId::ClaudeCode));
        }
        (Some(there), Some(entry)) if there == *entry => return Ok(None),
        _ => {}
    }
    let servers = root.entry(JSON_KEY).or_insert_with(|| json!({}));
    let Some(servers) = servers.as_object_mut() else {
        return Ok(None);
    };
    match entry {
        Some(entry) => {
            // What the person set beside it, such as a time limit, stays.
            let there = servers.entry(NAME).or_insert_with(|| json!({}));
            there["type"] = json!("stdio");
            there["command"] = json!(entry.command);
            there["args"] = json!(entry.args);
            there["env"] = json!(entry.env);
        }
        None => {
            // `remove` would change the order of the rest.
            servers.retain(|name, _| name != NAME);
            if servers.is_empty() {
                root.retain(|key, _| key != JSON_KEY);
            }
        }
    }
    Style::of(current).write(&root).map(Some)
}

fn toml(current: Option<&str>) -> Result<DocumentMut> {
    let text = current.unwrap_or_default();
    text.parse()
        .map_err(|_| anyhow!("config.toml isn't valid TOML, so Grace changed nothing."))
}

/// What Codex has under Grace's name, and whether it's switched on there. One
/// that starts no program, such as a server on the web, has an empty command.
fn toml_entry(doc: &DocumentMut) -> Option<(Entry, bool)> {
    let there = doc.get(TOML_KEY)?.get(NAME)?;
    let args = there.get("args").and_then(Item::as_array);
    let env = there.get("env").and_then(Item::as_table_like);
    let entry = Entry {
        command: there
            .get("command")
            .and_then(Item::as_str)
            .unwrap_or_default()
            .into(),
        args: args
            .into_iter()
            .flatten()
            .filter_map(|arg| arg.as_str().map(Into::into))
            .collect(),
        env: env
            .into_iter()
            .flat_map(TableLike::iter)
            .filter_map(|(name, to)| Some((name.to_string(), to.as_str()?.to_string())))
            .collect(),
    };
    let enabled = there.get("enabled").and_then(Item::as_bool);
    Some((entry, enabled != Some(false)))
}

fn in_toml(current: Option<&str>, entry: Option<&Entry>) -> Result<Option<String>> {
    let mut doc = toml(current)?;
    let layout =
        || anyhow!("config.toml isn't laid out the way Codex reads it, so Grace changed nothing.");
    match (toml_entry(&doc), entry) {
        (Some((there, _)), Some(_)) if !there.is_graces() => {
            return Err(someone_elses(ToolId::Codex));
        }
        (Some((there, _)), None) if !there.is_graces() => return Ok(None),
        (Some((there, true)), Some(entry)) if there == *entry => return Ok(None),
        (None, None) => return Ok(None),
        _ => {}
    }
    let servers = doc.entry(TOML_KEY).or_insert_with(|| {
        let mut servers = Table::new();
        servers.set_implicit(true);
        Item::Table(servers)
    });
    let servers = servers.as_table_like_mut().ok_or_else(layout)?;
    match entry {
        Some(entry) => {
            // What the person set beside it, such as a time limit, stays.
            let there = servers.entry(NAME).or_insert(Item::Table(Table::new()));
            let there = there.as_table_like_mut().ok_or_else(layout)?;
            there.insert("command", value(entry.command.as_str()));
            there.insert("args", value(entry.args.iter().collect::<Array>()));
            there.remove("enabled");
            match entry.env.is_empty() {
                true => there.remove("env"),
                false => there.insert("env", value(entry.env.iter().collect::<InlineTable>())),
            };
        }
        None => {
            servers.remove(NAME);
            if servers.is_empty() {
                doc.remove(TOML_KEY);
            }
        }
    }
    let text = doc.to_string();
    // The parser reads both line endings and writes one.
    Ok(Some(match current {
        Some(current) if current.contains("\r\n") => {
            text.replace("\r\n", "\n").replace('\n', "\r\n")
        }
        _ => text,
    }))
}

/// Where the copy of a file from before a change goes, if not in Grace's
/// folder: Claude Code's settings stay beside Claude Code's own copies, and
/// Codex's in Codex's folder.
pub(crate) fn backup_folder(path: &Path) -> Option<PathBuf> {
    let folder = path.parent()?;
    let name = path.file_name()?;
    if name == TOML_FILE {
        return Some(folder.join("grace-backups"));
    }
    if name != JSON_FILE {
        return None;
    }
    // `~/.claude.json` is beside the folder `.claude`; moved, it's inside.
    let home = match folder.join(".claude") {
        beside if beside.is_dir() => beside,
        _ => folder.to_path_buf(),
    };
    Some(home.join("backups"))
}

/// Claude Code's lock on its settings: a folder beside the file, there for as
/// long as someone writes. The other files have none.
pub(crate) struct Lock(Option<PathBuf>);

impl Lock {
    pub(crate) fn on(path: &Path) -> Result<Lock> {
        if path.file_name().is_none_or(|name| name != JSON_FILE) {
            return Ok(Lock(None));
        }
        let folder = path.with_file_name(format!("{JSON_FILE}.lock"));
        let until = Instant::now() + PATIENCE;
        loop {
            match fs::create_dir(&folder) {
                Ok(()) => return Ok(Lock(Some(folder))),
                // Windows says "denied" while a folder is on its way out.
                Err(err)
                    if matches!(
                        err.kind(),
                        ErrorKind::AlreadyExists | ErrorKind::PermissionDenied
                    ) && Instant::now() < until => {}
                // The folder it would be in isn't there, nor is the file.
                Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Lock(None)),
                Err(err) if err.kind() == ErrorKind::AlreadyExists => bail!(
                    "Claude Code is busy with its settings, so Grace changed nothing. Try again in a moment."
                ),
                Err(err) => {
                    return Err(err).with_context(|| format!("couldn't lock {}", path.display()));
                }
            }
            let taken = fs::metadata(&folder).and_then(|lock| lock.modified());
            let age = taken.map(|at| SystemTime::now().duration_since(at).unwrap_or_default());
            if age.is_ok_and(|age| age > STALE) {
                let _ = fs::remove_dir(&folder);
            }
            sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(folder) = &self.0 {
            let _ = fs::remove_dir(folder);
        }
    }
}
