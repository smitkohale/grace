//! `grace mcp`: what an AI can ask Grace while it works (spec §8.5). Claude
//! Code and Codex start it for each chat and talk to it over stdin and stdout
//! in MCP, one line of JSON-RPC per message. An AI can look things up and add
//! to Grace's own notes; it can't change a rule or take anything out.

use crate::changes::Structural;
use crate::config::Config;
use crate::connect::PlannedChange;
use crate::discover::DiscoveryEnv;
use crate::hook;
use crate::hooks_file::read_text;
use crate::keep::{self, Decision, Keep};
use crate::store::{ProjectRow, SessionQuery, SessionRow, Store};
use crate::{
    Redactor, ToolId, files, fixes, incidents, paths, resume, safe_stop, scan, tasks, timefmt,
};
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The versions of MCP that this server speaks, newest first.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// What the AI reads about Grace when a chat starts. Codex may show only the
/// first 512 characters.
const INSTRUCTIONS: &str = "Grace keeps this project's rules, its decisions and where the person left off, across all their AIs. Call get_context when you need to know what was done before this chat, and list_rules when you aren't sure of a rule. When the person decides something that later chats should know, call add_decision; for something to do later, add_task. If you notice that you broke one of the rules, tell the person and call report_violation. If you are stuck or made things worse, call safe_stop.";

const MAX_CHARS: usize = 500;

/// One AI's chat, as `grace mcp` was started for it.
pub struct Server {
    pub env: DiscoveryEnv,
    pub ai: ToolId,
    /// The folder the chat works in.
    pub folder: PathBuf,
    /// The chat's ID, when the AI says so as it starts the server.
    pub session_id: Option<String>,
}

/// What the AI says about the call itself.
struct Caller {
    folder: PathBuf,
    session_id: Option<String>,
    tool_use_id: Option<String>,
}

impl Server {
    /// The answer to one line from the AI; `None` when it wants none.
    pub fn answer(&self, line: &str) -> Option<String> {
        if line.trim().is_empty() {
            return None;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return Some(failure(&Value::Null, -32700, "This isn't valid JSON."));
        };
        let id = message.get("id")?;
        // An answer to a question, and Grace asks none.
        let method = message.get("method")?.as_str()?;
        let params = &message["params"];
        let result = match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let version = VERSIONS.into_iter().find(|one| *one == asked);
                json!({
                    "protocolVersion": version.unwrap_or(VERSIONS[0]),
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "grace",
                        "title": "Grace",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": INSTRUCTIONS,
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({ "tools": tools() }),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                match self.call(name, params) {
                    Some(answer) => said(answer),
                    None => {
                        let what = format!("Grace has no tool called “{name}”.");
                        return Some(failure(id, -32602, &what));
                    }
                }
            }
            other => {
                let what = format!("Grace doesn't know “{other}”.");
                return Some(failure(id, -32601, &what));
            }
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string())
    }

    /// Runs a tool; `None` when there's none with that name.
    fn call(&self, name: &str, params: &Value) -> Option<Result<String>> {
        let caller = self.caller(&params["_meta"]);
        let input = &params["arguments"];
        Some(match name {
            "get_context" => self.context(&caller),
            "list_rules" => rules_of(&caller.folder),
            "add_decision" => self.add_decision(&caller, input),
            "add_task" => self.add_task(&caller, input),
            "report_violation" => self.report(&caller, input),
            "safe_stop" => words(input, "what_happened").map(|why| {
                let (home, now) = (&self.env.grace_home, timefmt::now_ms());
                let Caller {
                    folder,
                    session_id,
                    tool_use_id,
                } = caller;
                safe_stop::ask(home, self.ai, &folder, session_id, tool_use_id, &why, now)
            }),
            _ => return None,
        })
    }

    /// Codex names the chat and its folder in every call. Claude Code names
    /// the call, which Grace can look up; the chat can be another one since
    /// the server started.
    fn caller(&self, meta: &Value) -> Caller {
        let codex = &meta["x-codex-turn-metadata"];
        let mut folders = codex["workspaces"].as_object().into_iter().flatten();
        let folder = match (folders.next(), folders.next()) {
            (Some((folder, _)), None) => PathBuf::from(folder),
            _ => self.folder.clone(),
        };
        let text = |value: &Value| value.as_str().map(String::from);
        Caller {
            folder,
            session_id: text(&meta["threadId"]).or_else(|| self.session_id.clone()),
            tool_use_id: text(&meta["claudecode/toolUseId"]),
        }
    }

    /// Grace's database, with what the AIs have written since.
    fn store(&self) -> Result<Store> {
        let config = Config::load(&self.env.grace_home)?;
        let mut store = Store::open(&self.env.grace_home.join("grace.db"))?;
        let adapters = scan::adapters_for(&config, &self.env);
        let redactor = Redactor::new(config.redact_emails);
        // Without it, Grace still answers from what she read before.
        if let Err(err) = scan::scan(&mut store, &adapters, &redactor, &mut |_| {}) {
            eprintln!("Grace couldn't read the latest chats: {err:#}");
        }
        Ok(store)
    }

    fn context(&self, caller: &Caller) -> Result<String> {
        let store = self.store()?;
        let chat = self.chat(&store, caller)?;
        let left_off = match project(&store, chat.as_ref(), &caller.folder)? {
            Some(project) => {
                let id = chat.map(|chat| chat.session_id).unwrap_or_default();
                resume::card_before(&store, project.id, &id)?
            }
            None => None,
        };
        let left_off = match left_off {
            Some(card) => resume::brief(&card, timefmt::now_ms()),
            None => "Grace knows no earlier chat in this project.".into(),
        };
        Ok(format!("{left_off}\n\n{}", rules_of(&caller.folder)?))
    }

    fn add_decision(&self, caller: &Caller, input: &Value) -> Result<String> {
        let text = words(input, "decision")?;
        let folder = hook::find_project(&caller.folder).ok_or_else(no_rules)?;
        let mut keep = Keep::load(&folder)?.ok_or_else(no_rules)?;
        let same = |one: &&Decision| one.text.eq_ignore_ascii_case(&text);
        if let Some(there) = keep.decisions()?.iter().find(same) {
            return Ok(format!("Grace has that already, as {}.", there.id));
        }
        let before = read_text(keep.path())?;
        let id = keep.add_decision(&text, &timefmt::now_rfc3339()[..10])?;
        let mut changes = vec![PlannedChange {
            file: "keep.toml".into(),
            path: keep.path().display().to_string(),
            summary: format!("Record decision {id} in keep.toml"),
            before,
            after: keep.to_text(),
            optional: false,
            structural: Some(Structural::RemoveDecision(id.clone())),
        }];
        // Every AI reads it there, if the person had Grace write her block.
        let agents = folder.join("AGENTS.md");
        let current = files::instructions(&folder, "AGENTS.md")?;
        let current = current.filter(|text| text.contains(keep::BEGIN_PREFIX));
        if let Some(current) = current {
            changes.push(PlannedChange {
                file: "AGENTS.md".into(),
                path: agents.display().to_string(),
                summary: format!("Add decision {id} to Grace's block in AGENTS.md"),
                after: keep::apply_block(Some(&current), &keep.rules()?, &keep.decisions()?)?,
                before: Some(current),
                optional: false,
                structural: Some(Structural::RenderBlock),
            });
        }
        let mut store = Store::open(&self.env.grace_home.join("grace.db"))?;
        let summary = format!("{} recorded decision {id}: {text}", self.ai.display_name());
        let folder = folder.display().to_string();
        fixes::write_group(
            &mut store,
            &self.env.grace_home,
            &folder,
            &summary,
            &changes,
        )?;
        Ok(format!(
            "Recorded as {id}: {text} The person can undo it in Grace, under Connections."
        ))
    }

    fn add_task(&self, caller: &Caller, input: &Value) -> Result<String> {
        let text = words(input, "task")?;
        let store = self.store()?;
        let chat = self.chat(&store, caller)?;
        let project = project(&store, chat.as_ref(), &caller.folder)?.ok_or_else(|| {
            anyhow!("Grace knows no chat in this folder, so there's no project to add the task to.")
        })?;
        let mut open = tasks::open(&store, &project.path)?.into_iter();
        if let Some(there) = open.find(|task| task.text.eq_ignore_ascii_case(&text)) {
            return Ok(format!("It's on the person's list already: {}", there.text));
        }
        let task = tasks::add(&store, &project.path, &text)?;
        Ok(format!(
            "Added to the person's tasks for {}: {}",
            project.name, task.text
        ))
    }

    fn report(&self, caller: &Caller, input: &Value) -> Result<String> {
        let rule = input["rule"].as_str().unwrap_or_default().trim();
        if rule.is_empty() {
            bail!("Name the rule by its ID, such as R1.");
        }
        let note = words(input, "what_happened")?;
        let mut store = self.store()?;
        let app = self.ai.display_name();
        let Some(chat) = self.chat(&store, caller)? else {
            if !Config::load(&self.env.grace_home)?.tool_enabled(self.ai) {
                bail!(
                    "Grace isn't reading {app}'s chats, so she can't look into it. The person can turn that on in Grace, under Connections."
                );
            }
            bail!("Grace couldn't find this chat, so she can't look into it. Tell the person.");
        };
        // Not the session's own count, which leaves out what no person typed.
        let latest: u32 = store.conn().query_row(
            "SELECT coalesce(max(turn), 0) FROM events WHERE session_ref = ?1",
            [chat.id],
            |row| row.get(0),
        )?;
        let ago = input["turns_ago"].as_u64().unwrap_or(0);
        let ago = u32::try_from(ago).unwrap_or(u32::MAX);
        let Some(turn) = latest.checked_sub(ago).filter(|turn| *turn > 0) else {
            let turns = if latest == 1 { "turn" } else { "turns" };
            bail!("This chat has only {latest} {turns}.");
        };
        let id = incidents::report(&mut store, chat.id, turn, rule, Some(&note))?;
        let detail = incidents::detail(&store, id)?;
        let breaks = detail.map(|found| found.breaks).unwrap_or_default();
        let found = breaks.into_iter().find(|one| one.turn == Some(turn));
        let found = found.context("the problem Grace just saved couldn't be read back")?;
        Ok(format!(
            "Saved for the person, who can see it in Grace. {}",
            found.verdict.sentence
        ))
    }

    /// The chat that asks, as Grace has read it.
    fn chat(&self, store: &Store, caller: &Caller) -> Result<Option<SessionRow>> {
        let called = caller.tool_use_id.as_deref();
        let by_call = called.map(|call| {
            store.conn().query_row(
                "SELECT e.session_ref FROM events e
                 WHERE e.kind = 'tool_call' AND json_extract(e.detail, '$.tool_use_id') = ?1
                   AND e.session_ref IN (SELECT id FROM sessions WHERE tool = ?2
                                         ORDER BY last_active_at DESC LIMIT 5)
                 LIMIT 1",
                [call, self.ai.as_str()],
                |row| row.get::<_, i64>(0),
            )
        });
        if let Some(found) = by_call.map(|found| found.optional()).transpose()?.flatten() {
            return store.session(found);
        }
        let Some(id) = &caller.session_id else {
            return Ok(None);
        };
        let latest = store.list_sessions(&SessionQuery {
            tool: Some(self.ai),
            limit: 200,
            ..SessionQuery::default()
        })?;
        Ok(latest.into_iter().find(|chat| chat.session_id == *id))
    }
}

/// The chat's project, or else the nearest one at or above `folder`.
fn project(store: &Store, chat: Option<&SessionRow>, folder: &Path) -> Result<Option<ProjectRow>> {
    let same = |path: &str| {
        let path = paths::forward_slashes(path);
        path.trim_end_matches('/').to_lowercase()
    };
    let projects = store.list_projects()?;
    let folders = match chat.and_then(|chat| chat.project_path.clone()) {
        Some(path) => vec![path],
        None => folder
            .ancestors()
            .map(|folder| folder.display().to_string())
            .collect(),
    };
    Ok(folders.iter().find_map(|folder| {
        let mut projects = projects.iter();
        projects
            .find(|project| same(&project.path) == same(folder))
            .cloned()
    }))
}

fn no_rules() -> anyhow::Error {
    anyhow!(
        "This project has no rules in Grace yet, so there's no place to keep it. The person can set them up in Grace."
    )
}

fn rules_of(folder: &Path) -> Result<String> {
    let project = hook::find_project(folder);
    let keep = project.map(|project| Keep::load(&project)).transpose()?;
    let Some(keep) = keep.flatten() else {
        return Ok("This project has no rules in Grace yet.".into());
    };
    let mut lines = vec!["The person's rules for this project:".to_string()];
    let rules = keep.rules()?;
    lines.extend(
        rules
            .iter()
            .map(|one| format!("- [{}] {}", one.id, one.text)),
    );
    let decisions = keep.decisions()?;
    if !decisions.is_empty() {
        lines.push("Decisions made so far:".into());
        lines.extend(
            decisions
                .iter()
                .map(|one| format!("- [{}] {}", one.id, one.text)),
        );
    }
    Ok(lines.join("\n"))
}

/// What the AI wrote for `name`: on one line, without secrets.
fn words(input: &Value, name: &str) -> Result<String> {
    let text = crate::one_line(input[name].as_str().unwrap_or_default());
    let text = text.trim();
    if text.is_empty() {
        bail!("Write {name} first.");
    }
    if text.chars().count() > MAX_CHARS {
        bail!("Say it in fewer than {MAX_CHARS} characters.");
    }
    Ok(Redactor::default().redact(text).into_owned())
}

/// A tool's answer. The AI reads what went wrong, too.
fn said(answer: Result<String>) -> Value {
    let failed = answer.is_err();
    let text = answer.unwrap_or_else(|err| format!("{err:#}"));
    json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
}

fn failure(id: &Value, code: i32, message: &str) -> String {
    let error = json!({ "code": code, "message": message });
    json!({ "jsonrpc": "2.0", "id": id, "error": error }).to_string()
}

fn tools() -> Value {
    let looks = json!({ "readOnlyHint": true, "openWorldHint": false });
    let adds = json!({
        "readOnlyHint": false,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": false,
    });
    let nothing = json!({ "type": "object", "properties": {}, "additionalProperties": false });
    let text = |about: &str| json!({ "type": "string", "description": about });
    json!([
        {
            "name": "get_context",
            "title": "Where you left off",
            "description": "Where the person left off in this project before this chat, in any of their AIs: what they last asked, what's still to do, the files changed and open problems. Also the project's rules and decisions.",
            "inputSchema": nothing,
            "annotations": looks,
        },
        {
            "name": "list_rules",
            "title": "The project's rules",
            "description": "The person's rules and decisions for this project, word for word, with their IDs.",
            "inputSchema": nothing,
            "annotations": looks,
        },
        {
            "name": "add_decision",
            "title": "Record a decision",
            "description": "Records a decision that the person made, so that every later chat knows it. Only for what the person decided, not for your own ideas.",
            "inputSchema": {
                "type": "object",
                "properties": { "decision": text("The decision in one short sentence, such as: Use PostgreSQL, not MySQL.") },
                "required": ["decision"],
            },
            "annotations": adds,
        },
        {
            "name": "add_task",
            "title": "Add a task",
            "description": "Adds something to do later to the person's task list for this project.",
            "inputSchema": {
                "type": "object",
                "properties": { "task": text("The task in a few words, such as: Add a price to every item.") },
                "required": ["task"],
            },
            "annotations": adds,
        },
        {
            "name": "report_violation",
            "title": "Report a broken rule",
            "description": "Tells Grace that you broke one of the project's rules in this chat. She looks into why, for the person.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "rule": text("The rule's ID, such as R1."),
                    "what_happened": text("What you did, in one short sentence."),
                    "turns_ago": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "0 for since the person's last message (the default), 1 for the message before that, and so on.",
                    },
                },
                "required": ["rule", "what_happened"],
            },
            "annotations": adds,
        },
        {
            "name": "safe_stop",
            "title": "Safe stop",
            "description": "Call it when you are stuck, made things worse, or can only go on by breaking a rule. Grace keeps the files as they are and lets the person know. It takes nothing back: only the person can do that. Then stop and wait for them.",
            "inputSchema": {
                "type": "object",
                "properties": { "what_happened": text("What went wrong, in one short sentence.") },
                "required": ["what_happened"],
            },
            "annotations": adds,
        },
    ])
}
